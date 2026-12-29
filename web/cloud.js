// "Build in the cloud": starts the web native mods workflow (.github/workflows/web-native-mods.yml) from the
// launcher with the mods that are on, waits for it, and keeps the finished game in the browser (builds.js).
// It uses GitHub's REST API with a token the player pastes in Settings: a fine-grained token for the build
// repository with Actions: read and write, and Contents: read. The token stays in this browser
// (localStorage) and is sent only to api.github.com.
import { buildsImport } from "./builds.js";
const CLOUD_TOKEN_KEY = "horizon.launcher.build-token";
const CLOUD_API = "https://api.github.com";
// A workflow input holds 65535 characters; the files go in as base64 inside JSON.
const CLOUD_INPUT_LIMIT = 60000;

export function cloudToken() {
  try {
    return localStorage.getItem(CLOUD_TOKEN_KEY) ?? "";
  } catch {
    return "";
  }
}

export function cloudSetToken(token) {
  try {
    if (token) localStorage.setItem(CLOUD_TOKEN_KEY, token);
    else localStorage.removeItem(CLOUD_TOKEN_KEY);
  } catch {}
}

function cloudBase64(bytes) {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
}

function cloudWait(ms, signal) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener("abort", () => (clearTimeout(timer), reject(new DOMException("cancelled", "AbortError"))), { once: true });
  });
}

async function cloudCall(token, path, options = {}) {
  const response = await fetch(path.startsWith("http") ? path : `${CLOUD_API}${path}`, {
    ...options,
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: "application/vnd.github+json",
      "X-GitHub-Api-Version": "2022-11-28",
      ...options.headers,
    },
  });
  if (!response.ok && response.status !== 204) {
    let detail = "";
    try {
      detail = (await response.json()).message ?? "";
    } catch {}
    const hint =
      response.status === 401 ? " (the token was refused)" : response.status === 403 || response.status === 404 ? " (does the token reach this repository with Actions: write?)" : "";
    throw new Error(`GitHub said ${response.status} ${detail}${hint}`.trim());
  }
  return response;
}

// Builds the game for `mods` ([{file, bytes}]) with build key `key`. `repo` is "owner/name", `ref` the
// branch that has the workflow. `status(text)` is told what is happening; `signal` cancels the wait
// (the run itself carries on in GitHub). Resolves to the keys kept in this browser.
export async function cloudBuild({ repo, ref, token, mods, key, status, signal }) {
  if (!token) throw new Error("Paste a GitHub token in Settings first.");
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) throw new Error("Settings > Build repository must look like owner/name.");
  const files = {};
  for (const mod of mods) files[mod.file] = cloudBase64(mod.bytes);
  const inputs = JSON.stringify(files);
  if (inputs.length > CLOUD_INPUT_LIMIT) {
    throw new Error(
      "These mods are too big for the one-click build (GitHub allows about 45 KB of files in one go). " +
        "Run Actions > web native mods yourself and use Import a build zip.",
    );
  }
  const started = Date.now();
  status("Starting the build…");
  await cloudCall(token, `/repos/${repo}/actions/workflows/web-native-mods.yml/dispatches`, {
    method: "POST",
    // Mods made from the template pin the Horizon commit they were written on, and the web game is newer:
    // try them anyway (the build says which part does not apply if one does not).
    body: JSON.stringify({ ref, inputs: { mods_b64: inputs, key, allow_version_mismatch: "true" } }),
  });
  // The dispatch answers with nothing: find the run by the key in its name.
  let run = null;
  for (let tries = 0; tries < 12 && !run; tries++) {
    await cloudWait(5000, signal);
    const runs = await (await cloudCall(token, `/repos/${repo}/actions/workflows/web-native-mods.yml/runs?event=workflow_dispatch&per_page=10`)).json();
    run = (runs.workflow_runs ?? []).find((r) => (r.display_title ?? "").includes(key) && Date.parse(r.created_at) >= started - 120000) ?? null;
  }
  if (!run) throw new Error("The build was started but its run did not show up. Look in the repository's Actions tab.");
  // A build compiles the whole game: the first one takes about 15 minutes.
  for (;;) {
    const now = await (await cloudCall(token, `/repos/${repo}/actions/runs/${run.id}`)).json();
    const minutes = Math.max(0, Math.round((Date.now() - started) / 60000));
    if (now.status === "completed") {
      if (now.conclusion !== "success") throw new Error(`The build ${now.conclusion}. Its log: ${now.html_url}`);
      break;
    }
    status(`${now.status === "queued" ? "Waiting for a runner" : "Building the game"}… ${minutes} min (${now.html_url})`);
    await cloudWait(20000, signal);
  }
  status("Downloading the build…");
  const release = await (await cloudCall(token, `/repos/${repo}/releases/tags/web-native-${key}`)).json();
  const asset = (release.assets ?? []).find((a) => a.name === `web-native-${key}.zip`);
  if (!asset) throw new Error(`The build finished but its release has no web-native-${key}.zip: ${release.html_url}`);
  let zip;
  try {
    zip = new Uint8Array(await (await cloudCall(token, asset.url, { headers: { Accept: "application/octet-stream" } })).arrayBuffer());
  } catch (error) {
    throw new Error(
      `The build is ready but the browser could not download it (${error?.message ?? error}). ` +
        `Download web-native-${key}.zip from ${release.html_url} and use Import a build zip.`,
    );
  }
  status("Keeping the build in this browser…");
  return buildsImport(zip);
}
