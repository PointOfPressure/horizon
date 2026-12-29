//! Which graphics API the page opens: WebGPU, or WebGL 2 for browsers without it.
//!
//! The choice is made before the canvas is touched. A canvas that got a `webgpu`
//! context can never give a `webgl2` one, so WebGPU is probed without a canvas
//! (`navigator.gpu.requestAdapter()` then `requestDevice()`) and only a working
//! device selects it. `?renderer=webgpu` and `?renderer=webgl` override the probe.
//! wgpu's own fallback over `Backends::all()` is never used (gfx-rs/wgpu#6166).
use horizon_client_render::graphics::WebBackend;
use js_sys::{Function, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Detects if the current browser is Firefox or Safari (which have more limited WebGPU support).
fn is_firefox_or_safari() -> bool {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into()).ok();
    let user_agent = navigator
        .and_then(|n| Reflect::get(&n, &"userAgent".into()).ok())
        .and_then(|ua| ua.as_string())
        .unwrap_or_default()
        .to_ascii_lowercase();
    // Chrome, Edge and Opera all carry "Safari/537.36" in their user agent; only a
    // user agent with "safari" and none of the Chromium tokens is really Safari.
    let chromium = ["chrome", "chromium", "crios", "edg", "opr", "android"]
        .iter()
        .any(|t| user_agent.contains(t));
    user_agent.contains("firefox") || (user_agent.contains("safari") && !chromium)
}

/// What `?renderer=` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    Auto,
    WebGpu,
    WebGl,
}

/// The `renderer` value of a query string (`?renderer=webgl&..`).
fn parse(search: &str) -> Request {
    let value = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == "renderer")
        .map(|(_, value)| value.to_ascii_lowercase());
    match value.as_deref() {
        Some("webgpu") => Request::WebGpu,
        Some("webgl" | "webgl2") => Request::WebGl,
        _ => Request::Auto,
    }
}

/// Calls `object.method()` and awaits the promise it returns.
async fn call(object: &JsValue, method: &str) -> Result<JsValue, JsValue> {
    let function: Function = Reflect::get(object, &method.into())?.dyn_into()?;
    let result = function.call0(object)?;
    JsFuture::from(result.dyn_into::<Promise>()?).await
}

/// The page's `navigator.gpu`, when the browser has WebGPU.
fn navigator_gpu() -> Option<JsValue> {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into()).ok()?;
    let gpu = Reflect::get(&navigator, &"gpu".into()).ok()?;
    (!gpu.is_undefined() && !gpu.is_null()).then_some(gpu)
}

/// The texture array layers WebGPU must offer for the probe to pass: vanilla's block
/// sprites take 1291 in one array (renderer `check_layers`), with room for a few more.
/// Software WebGPU adapters give 256 and could not open the renderer.
/// Firefox and Safari may have lower limits, so we use a lower threshold for them.
fn min_array_layers() -> f64 {
    if is_firefox_or_safari() {
        1024.0 // Firefox/Safari often have lower maxTextureArrayLayers
    } else {
        1536.0
    }
}

/// Whether an adapter's `info` text (vendor, architecture, device, description, in one
/// string) or its fallback flag says it draws on the CPU. Chrome's SwiftShader reports
/// vendor "google" and architecture "swiftshader", and can pass the layer check; a game
/// on it draws a frame in seconds and the page looks black, while WebGL 2 on the same
/// browser runs on the real GPU.
fn is_software(info: &str, fallback: bool) -> bool {
    let info = info.to_ascii_lowercase();
    fallback
        || [
            "swiftshader",
            "llvmpipe",
            "lavapipe",
            "softpipe",
            "software",
        ]
        .iter()
        .any(|name| info.contains(name))
}

/// The adapter's `info` fields in one string, and whether it calls itself a fallback.
fn adapter_identity(adapter: &JsValue) -> (String, bool) {
    let info = Reflect::get(adapter, &"info".into())
        .ok()
        .filter(|i| !i.is_undefined() && !i.is_null());
    let text = ["vendor", "architecture", "device", "description"]
        .iter()
        .filter_map(|key| {
            info.as_ref()
                .and_then(|i| Reflect::get(i, &(*key).into()).ok())
        })
        .filter_map(|value| value.as_string())
        .collect::<Vec<_>>()
        .join(" ");
    // `isFallbackAdapter` moved from the adapter to its `info` in newer browsers.
    let fallback = [Some(adapter.clone()), info]
        .into_iter()
        .flatten()
        .filter_map(|o| Reflect::get(&o, &"isFallbackAdapter".into()).ok())
        .any(|v| v.as_bool() == Some(true));
    (text, fallback)
}

/// Whether WebGPU gives an adapter and a device, which is then destroyed.
async fn webgpu_works(gpu: &JsValue) -> Result<(), String> {
    let describe = |e: JsValue| e.as_string().unwrap_or_else(|| format!("{e:?}"));
    let adapter = call(gpu, "requestAdapter").await.map_err(describe)?;
    if adapter.is_null() || adapter.is_undefined() {
        return Err("no WebGPU adapter".to_owned());
    }
    let (identity, fallback) = adapter_identity(&adapter);
    if is_software(&identity, fallback) {
        return Err(format!("a software WebGPU adapter ({})", identity.trim()));
    }
    let layers = Reflect::get(&adapter, &"limits".into())
        .and_then(|limits| Reflect::get(&limits, &"maxTextureArrayLayers".into()))
        .ok()
        .and_then(|layers| layers.as_f64())
        .unwrap_or(0.0);
    let required = min_array_layers();
    if layers < required {
        return Err(format!(
            "only {layers} texture array layers (need {required})"
        ));
    }
    // For Firefox/Safari, also check for critical features
    if is_firefox_or_safari() {
        let features = Reflect::get(&adapter, &"features".into()).ok();
        if let Some(features) = features {
            // Check for multi-draw indirect count support (critical for performance)
            let has_multi_draw = Reflect::get(&features, &"multiDrawIndirectCount".into())
                .ok()
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !has_multi_draw {
                log::warn!(
                    "Horizon web: Firefox/Safari adapter missing multiDrawIndirectCount; performance may be reduced"
                );
            }
        }
    }
    let device = call(&adapter, "requestDevice").await.map_err(describe)?;
    if let Ok(destroy) = Reflect::get(&device, &"destroy".into())
        && let Ok(destroy) = destroy.dyn_into::<Function>()
    {
        let _ = destroy.call0(&device);
    }
    Ok(())
}

/// Picks the graphics API and records it for the renderer. `Err` when a
/// `?renderer=webgpu` override asks for an API the browser lacks.
pub async fn choose() -> Result<WebBackend, String> {
    let search = Reflect::get(&js_sys::global(), &"location".into())
        .and_then(|location| Reflect::get(&location, &"search".into()))
        .ok()
        .and_then(|search| search.as_string())
        .unwrap_or_default();
    let backend = match parse(&search) {
        Request::WebGl => WebBackend::WebGl,
        Request::WebGpu => match navigator_gpu() {
            Some(_) => WebBackend::WebGpu,
            None => return Err("this browser has no WebGPU (?renderer=webgpu)".to_owned()),
        },
        Request::Auto => match navigator_gpu() {
            Some(gpu) => match webgpu_works(&gpu).await {
                Ok(()) => WebBackend::WebGpu,
                Err(reason) => {
                    log::warn!("Horizon web: WebGPU unusable ({reason}); using WebGL 2");
                    WebBackend::WebGl
                }
            },
            None => {
                log::info!("Horizon web: no navigator.gpu; using WebGL 2");
                WebBackend::WebGl
            }
        },
    };
    horizon_client_render::graphics::set_web_backend(backend);
    Ok(backend)
}

#[cfg(test)]
mod tests {
    use super::{Request, is_software, parse};

    #[test]
    fn query_overrides() {
        assert_eq!(parse(""), Request::Auto);
        assert_eq!(parse("?renderer=webgl"), Request::WebGl);
        assert_eq!(parse("?a=1&renderer=webgpu"), Request::WebGpu);
        assert_eq!(parse("?renderer=other"), Request::Auto);
    }

    #[test]
    fn software_adapters() {
        // Chrome with enable-unsafe-webgpu on an AMD laptop (26 Nov 2026): vendor and architecture.
        assert!(is_software("google swiftshader", false));
        assert!(is_software("mesa llvmpipe (LLVM 20.1.2, 256 bits)", false));
        assert!(is_software("", true));
        assert!(!is_software("amd rdna-2", false));
        assert!(!is_software("nvidia ampere", false));
        assert!(!is_software("", false));
    }
}
