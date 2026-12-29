//! The wire format of an Eaglercraft server: the EaglerXServer plugin in front
//! of a Minecraft proxy, reached from the browser by a `ws:`/`wss:` URL.
//!
//! The plugin logs in to the backend for its player: the client offers Eagler
//! protocol 5 with this game's protocol number, then sends its name, and the
//! proxy makes the handshake, login start and login acknowledgement itself.
//! What follows is the plain game protocol, one packet per binary message
//! with no length prefix, never compressed or encrypted (so online-mode
//! backends are out). A server's status is a text query, `Accept: motd`.
//!
//! This module only builds and reads the plugin's messages; the browser's
//! `horizon-client-web` runs the exchange over its WebSocket. Players wear
//! the skin and cape they send in the login's profile data ([`profile_data`]);
//! the others' come from the plugin's own messages, which start with `0xEE`
//! in the play phase ([`request_textures`], [`plugin_messages`]).
use crate::buf::{Reader, Writer};

/// The Eagler protocol offered: 5 is the one whose Minecraft protocol list
/// isn't capped at 1.12's (340) by default.
pub const EAGLER_PROTOCOL: u16 = 5;
/// The message that ends the client's part of the login.
pub const FINISH_LOGIN: [u8; 1] = [0x08];
/// The query that makes the plugin answer with its MOTD as text.
pub const MOTD_QUERY: &str = "Accept: motd";
/// First byte of a plugin message in the play phase; no game packet id is.
pub const PLUGIN_MESSAGE: u8 = 0xEE;

/// A JSON text component.
pub fn text(message: &str) -> String {
    serde_json::json!({ "text": message }).to_string()
}

fn str8(w: &mut Writer, s: &str) {
    let mut end = s.len().min(255);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    w.u8(end as u8);
    w.data.extend_from_slice(&s.as_bytes()[..end]);
}

/// CLIENT_VERSION: the "legacy" marker 2, the Eagler protocols, the Minecraft
/// ones, brand, version, no password, the name.
pub fn client_version(minecraft_protocol: i32, name: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(0x01);
    w.u8(0x02);
    w.u16(1);
    w.u16(EAGLER_PROTOCOL);
    w.u16(1);
    w.u16(u16::try_from(minecraft_protocol).unwrap_or(u16::MAX));
    str8(&mut w, "Horizon");
    str8(&mut w, env!("CARGO_PKG_VERSION"));
    w.u8(0);
    str8(&mut w, name);
    w.data
}

/// Whether `reply` is the plugin's SERVER_VERSION.
pub fn is_server_version(reply: &[u8]) -> bool {
    reply.first() == Some(&0x02)
}

/// REQUEST_LOGIN: the name, the default server, no password, no cookie, no
/// capabilities.
pub fn request_login(name: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(0x04);
    str8(&mut w, name);
    str8(&mut w, "default");
    w.u8(0);
    w.u8(0);
    w.u8(0);
    w.varint(0);
    w.u8(0);
    w.data
}

/// ALLOW_LOGIN: the name and UUID the server gave the player.
pub fn allow_login(reply: &[u8]) -> Option<(String, u128)> {
    let mut r = Reader::new(reply);
    if r.u8().ok()? != 0x05 {
        return None;
    }
    let n = r.u8().ok()?;
    let name = String::from_utf8_lossy(r.bytes(n.into()).ok()?).into_owned();
    let uuid = (u128::from(r.i64().ok()? as u64) << 64) | u128::from(r.i64().ok()? as u64);
    Some((name, uuid))
}

/// Whether `reply` is the plugin's FINISH_LOGIN answer, which ends the login.
pub fn is_login_finished(reply: &[u8]) -> bool {
    reply.first() == Some(&0x09)
}

/// The plugin's ways of saying no: a version mismatch, a refused login, a
/// redirect elsewhere or an error, as the reason (a JSON component) the
/// client shows. `Ok` for any other message.
pub fn refusal(reply: &[u8]) -> Result<(), String> {
    let mut r = Reader::new(reply);
    let reason = (|| -> crate::Result<Option<String>> {
        Ok(match r.u8()? {
            // VERSION_MISMATCH: the Eagler protocols, the Minecraft range,
            // then a message.
            0x03 => {
                let n = r.u16()?;
                r.bytes(2 * usize::from(n))?;
                r.u16()?;
                let (min, max) = (r.u16()?, r.u16()?);
                let n = r.u8()?;
                let message = String::from_utf8_lossy(r.bytes(n.into())?).into_owned();
                Some(text(&format!(
                    "{message} (this server takes Minecraft protocols {min} to {max})"
                )))
            }
            // DENY_LOGIN: a JSON component.
            0x06 => {
                let n = r.u16()?;
                Some(String::from_utf8_lossy(r.bytes(n.into())?).into_owned())
            }
            0x0A => {
                let n = r.u16()?;
                let to = String::from_utf8_lossy(r.bytes(n.into())?).into_owned();
                Some(text(&format!("This server sends its players to {to}")))
            }
            // ERROR: a code, then the message (u16-long once the version is
            // settled, u8-long before; tell them apart by what fits).
            0xFF => {
                let code = r.u8()?;
                let rest = r.rest();
                let message = match rest {
                    [a, b, m @ ..] if usize::from(u16::from_be_bytes([*a, *b])) == m.len() => m,
                    [_, m @ ..] => m,
                    [] => &[],
                };
                let message = String::from_utf8_lossy(message);
                Some(match serde_json::from_str::<serde_json::Value>(&message) {
                    Ok(v) if v.is_object() => message.into_owned(),
                    _ if message.is_empty() => text(&format!("Eaglercraft error {code}")),
                    _ => text(&message),
                })
            }
            _ => None,
        })
    })();
    match reason {
        Ok(None) => Ok(()),
        Ok(Some(reason)) => Err(reason),
        Err(_) => Err(text("Unexpected reply from the Eaglercraft server")),
    }
}

/// The MOTD's icon: 64×64 pixels, four bytes each (red, green, blue, alpha).
pub const ICON_BYTES: usize = 64 * 64 * 4;

/// Whether the MOTD reply says an icon follows as a message of its own.
pub fn motd_has_icon(reply: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(reply).is_ok_and(|r| r["data"]["icon"] == true)
}

/// `{"type":"motd","data":{"motd":[..],"online":n,"max":n,"players":[..]}}`
/// as a vanilla status, with the icon's pixels (64×64, RGBA) as its favicon.
pub fn status_json(reply: &str, protocol: i32, icon: Option<&[u8]>) -> serde_json::Value {
    let reply: serde_json::Value = serde_json::from_str(reply).unwrap_or_default();
    let data = &reply["data"];
    let motd = data["motd"]
        .as_array()
        .map(|lines| {
            lines
                .iter()
                .filter_map(|l| l.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let sample: Vec<_> = data["players"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str())
        .map(|name| serde_json::json!({ "name": name, "id": "00000000-0000-0000-0000-000000000000" }))
        .collect();
    let mut status = serde_json::json!({
        "version": { "name": reply["name"].as_str().unwrap_or("Eaglercraft"), "protocol": protocol },
        "players": {
            "online": data["online"].as_i64().unwrap_or(0),
            "max": data["max"].as_i64().unwrap_or(0),
            "sample": sample,
        },
        "description": { "text": motd },
    });
    if let Some(pixels) = icon.filter(|p| p.len() == ICON_BYTES) {
        let png = base64(&png(64, 64, pixels));
        status["favicon"] = format!("data:image/png;base64,{png}").into();
    }
    status
}

fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `rgba` pixels as a PNG, the form a vanilla status carries its favicon in.
pub fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    use std::io::Write;
    // Each row starts with its filter type: none.
    let mut rows = Vec::with_capacity(rgba.len() + height as usize);
    for row in rgba.chunks_exact(width as usize * 4) {
        rows.push(0);
        rows.extend_from_slice(row);
    }
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = zlib.write_all(&rows);
    let data = zlib.finish().unwrap_or_default();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(body);
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out.extend_from_slice(&crc.sum().to_be_bytes());
    };
    let mut header = [0; 13];
    header[..4].copy_from_slice(&width.to_be_bytes());
    header[4..8].copy_from_slice(&height.to_be_bytes());
    // 8-bit RGBA, deflate, adaptive filtering, no interlace.
    header[8..].copy_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    out
}

/// A skin as the plugin carries it (`skin_v2`'s pixels): 64×64, three bytes
/// a pixel, blue, green, then red's top seven bits under alpha's top bit.
const SKIN_BYTES: usize = 64 * 64 * 3;
/// A cape as the plugin carries it: the 23×17 pixels of the 64×32 cape that
/// show, blue, green and red.
const CAPE_BYTES: usize = 23 * 17 * 3;

/// A 64×64 RGBA skin in the plugin's packing.
pub fn pack_skin(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(SKIN_BYTES);
    for p in rgba.chunks_exact(4).take(64 * 64) {
        out.extend_from_slice(&[p[2], p[1], (p[0] >> 1) | (p[3] & 0x80)]);
    }
    out.resize(SKIN_BYTES, 0);
    out
}

/// The plugin's packing back as a 64×64 RGBA skin (one bit of alpha).
pub fn unpack_skin(packed: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 * 64 * 4);
    for p in packed.chunks_exact(3).take(64 * 64) {
        let alpha = if p[2] & 0x80 != 0 { 255 } else { 0 };
        out.extend_from_slice(&[(p[2] & 0x7F) << 1, p[1], p[0], alpha]);
    }
    out.resize(64 * 64 * 4, 0);
    out
}

/// Where each of the cape's 23×17 pixels is in the 64×32 cape
/// (SkinConverter.convertCape64x32RGBAto23x17RGB): the first 22 columns of
/// the top 17 rows, and column 22 of rows 11 to 21 in that column's rows 6
/// to 16.
fn cape_pixels() -> impl Iterator<Item = (usize, usize)> {
    let main = (0..17).flat_map(|y| (0..22).map(move |x| (y * 64 + x, y * 23 + x)));
    let edge = (0..11).map(|y| ((y + 11) * 64 + 22, (y + 6) * 23 + 22));
    main.chain(edge)
}

/// A 64×32 RGBA cape in the plugin's packing.
pub fn pack_cape(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0; CAPE_BYTES];
    for (from, to) in cape_pixels() {
        if let Some(p) = rgba.get(from * 4..from * 4 + 4) {
            out[to * 3..to * 3 + 3].copy_from_slice(&[p[2], p[1], p[0]]);
        }
    }
    out
}

/// The plugin's packing back as a 64×32 RGBA cape.
pub fn unpack_cape(packed: &[u8]) -> Vec<u8> {
    let mut out = vec![0; 64 * 32 * 4];
    for (to, from) in cape_pixels() {
        if let Some(p) = packed.get(from * 3..from * 3 + 3) {
            out[to * 4..to * 4 + 4].copy_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    out
}

/// PROFILE_DATA with the skin (custom: 2, the model, the pixels as `skin_v2`)
/// and cape (custom: 2, the pixels as `cape_v1`), or `None` when neither is
/// set (the plugin then gives the default ones). The skin is 64×64 RGBA with
/// slim (three-pixel) arms or not; the cape 64×32 RGBA.
pub fn profile_data(skin: Option<(&[u8], bool)>, cape: Option<&[u8]>) -> Option<Vec<u8>> {
    let mut entries: Vec<(&str, Vec<u8>)> = Vec::new();
    if let Some((rgba, slim)) = skin {
        let mut data = vec![2, u8::from(slim)];
        data.extend_from_slice(&pack_skin(rgba));
        entries.push(("skin_v2", data));
    }
    if let Some(rgba) = cape {
        let mut data = vec![2];
        data.extend_from_slice(&pack_cape(rgba));
        entries.push(("cape_v1", data));
    }
    if entries.is_empty() {
        return None;
    }
    // A count, then each entry's type (u8-long) and data (u16-long).
    let mut w = Writer::new();
    w.u8(0x07);
    w.u8(entries.len() as u8);
    for (kind, data) in &entries {
        str8(&mut w, kind);
        w.u16(data.len() as u16);
        w.data.extend_from_slice(data);
    }
    Some(w.data)
}

/// Another player's skin, as the plugin gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skin {
    /// One of Eaglercraft's preset skins (EnumPresetSkins: 0 Default Steve,
    /// 1 Default Alex...).
    Preset(u32),
    /// 64×64 RGBA.
    Custom { rgba: Vec<u8>, slim: bool },
}

/// Another player's skin and cape (64×32 RGBA, `None` for the preset ones,
/// which have no picture here).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherLook {
    pub skin: Skin,
    pub cape: Option<Vec<u8>>,
}

/// CPacketGetOtherTexturesV5EAG: asks the plugin for a player's skin and
/// cape; the answer carries `request`.
pub fn request_textures(request: i32, uuid: u128) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(PLUGIN_MESSAGE);
    w.u8(0x03);
    w.varint(request);
    w.i64((uuid >> 64) as i64);
    w.i64(uuid as i64);
    w.data
}

/// The plugin's messages after their `0xEE`: one packet, or `0xFF`, a count
/// and that many packets, each after its length.
pub fn plugin_messages(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    if data.first() == Some(&0xFF) {
        let mut r = Reader::new(data);
        let _ = (|| -> crate::Result<()> {
            r.u8()?;
            for _ in 0..r.varint()? {
                let n = usize::try_from(r.varint()?).unwrap_or(0);
                out.push(r.bytes(n)?);
            }
            Ok(())
        })();
    } else {
        out.push(data);
    }
    out
}

/// SPacketOtherTexturesV5EAG (the request id, the skin id and the cape id, a
/// negative one followed by its pixels) is the one plugin message read; the
/// rest (voice, notifications, its pause menu...) give `None`.
pub fn textures(data: &[u8]) -> Option<(i32, OtherLook)> {
    let mut r = Reader::new(data);
    (|| -> crate::Result<Option<(i32, OtherLook)>> {
        if r.u8()? != 0x05 {
            return Ok(None);
        }
        let request = r.varint()?;
        let skin = r.varint()?;
        let cape = r.varint()?;
        let skin = if skin < 0 {
            // -(model id) - 1, the model's top bit set: 1 is Alex's arms.
            let model = (-(skin + 1)) & 0x7F;
            Skin::Custom {
                rgba: unpack_skin(r.bytes(SKIN_BYTES)?),
                slim: model == 1,
            }
        } else {
            Skin::Preset(skin as u32)
        };
        let cape = (cape < 0)
            .then(|| r.bytes(CAPE_BYTES).map(unpack_cape))
            .transpose()?;
        Ok(Some((request, OtherLook { skin, cape })))
    })()
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_client_offers_eagler_5_with_this_games_protocol() {
        let hello = client_version(777, "Steve");
        // Eagler 5 offered with Minecraft 777 (0x0309).
        assert_eq!(&hello[..8], &[0x01, 0x02, 0, 1, 0, 5, 0, 1]);
        assert_eq!(&hello[8..10], &[0x03, 0x09]);
        assert_eq!(
            request_login("Steve"),
            [&[0x04, 5][..], b"Steve", &[7], b"default", &[0, 0, 0, 0, 0]].concat()
        );
    }

    #[test]
    fn allow_login_gives_the_name_and_uuid() {
        let uuid = crate::crypto::offline_uuid("Steve");
        let mut allow = vec![0x05, 5];
        allow.extend_from_slice(b"Steve");
        allow.extend_from_slice(&uuid.to_be_bytes());
        allow.extend_from_slice(&[0, 0]);
        assert_eq!(allow_login(&allow), Some(("Steve".into(), uuid)));
        assert_eq!(allow_login(&[0x09]), None);
        assert!(is_login_finished(&[0x09]) && is_server_version(&[0x02, 0]));
    }

    #[test]
    fn a_refusal_carries_the_reason() {
        let reason = br#"{"text":"Banned"}"#;
        let mut deny = vec![0x06, 0, reason.len() as u8];
        deny.extend_from_slice(reason);
        assert_eq!(
            refusal(&deny),
            Err(String::from_utf8(reason.to_vec()).unwrap())
        );
        assert_eq!(refusal(&[0x02, 0, 5]), Ok(()));
        assert!(refusal(&[0x03]).is_err());
    }

    #[test]
    fn status_comes_from_the_motd_query() {
        let reply = r#"{"name":"Lobby","type":"motd","data":{"motd":["A","B"],"online":3,"max":20,"players":["Alex"]}}"#;
        let json = status_json(reply, 777, None);
        assert_eq!(json["description"]["text"], "A\nB");
        assert_eq!(json["players"]["online"], 3);
        assert_eq!(json["players"]["sample"][0]["name"], "Alex");
        assert_eq!(json["version"]["protocol"], 777);
        assert!(!motd_has_icon(reply));
    }

    #[test]
    fn the_motd_icon_becomes_the_favicon() {
        let pixels: Vec<u8> = (0..ICON_BYTES).map(|i| i as u8).collect();
        let reply = r#"{"type":"motd","data":{"motd":["A"],"icon":true}}"#;
        assert!(motd_has_icon(reply));
        let json = status_json(reply, 777, Some(&pixels));
        let favicon = json["favicon"].as_str().unwrap();
        let encoded = favicon.strip_prefix("data:image/png;base64,").unwrap();
        assert_eq!(encoded, base64(&png(64, 64, &pixels)));

        // The PNG: its signature, a 64×64 RGBA header, and the rows behind filter bytes.
        let png = png(64, 64, &pixels);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[16..29], &[0, 0, 0, 64, 0, 0, 0, 64, 8, 6, 0, 0, 0]);
        let idat = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let mut rows = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::ZlibDecoder::new(&png[41..41 + idat]),
            &mut rows,
        )
        .unwrap();
        assert_eq!(rows.len(), 64 * (1 + 64 * 4));
        for (row, expected) in rows.chunks(1 + 64 * 4).zip(pixels.chunks(64 * 4)) {
            assert_eq!((row[0], &row[1..]), (0, expected));
        }
        assert!(png.ends_with(b"IEND\xae\x42\x60\x82"));
    }

    #[test]
    fn base64_pads() {
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
    }

    #[test]
    fn skins_and_capes_pack_as_the_plugin_does() {
        let mut skin = vec![0u8; 64 * 64 * 4];
        skin[..8].copy_from_slice(&[200, 100, 50, 255, 9, 8, 7, 0]);
        let packed = pack_skin(&skin);
        assert_eq!(packed.len(), 12288);
        // Blue, green, red's top seven bits under alpha's top bit.
        assert_eq!(&packed[..6], &[50, 100, 100 | 0x80, 7, 8, 4]);
        let back = unpack_skin(&packed);
        assert_eq!(&back[..8], &[200, 100, 50, 255, 8, 8, 7, 0]);

        let mut cape = vec![0u8; 64 * 32 * 4];
        // (22, 11) lands at (22, 6) of the 23×17 picture.
        let at = (11 * 64 + 22) * 4;
        cape[at..at + 4].copy_from_slice(&[1, 2, 3, 255]);
        let packed = pack_cape(&cape);
        assert_eq!(packed.len(), 1173);
        let to = (6 * 23 + 22) * 3;
        assert_eq!(&packed[to..to + 3], &[3, 2, 1]);
        assert_eq!(&unpack_cape(&packed)[at..at + 4], &[1, 2, 3, 255]);
    }

    #[test]
    fn other_players_textures_are_read() {
        let mut w = Writer::new();
        w.u8(0x05);
        w.varint(4);
        // A custom skin with Alex's arms (model 1, its top bit set), a
        // preset cape.
        w.varint(-(0x81) - 1);
        w.varint(3);
        w.data.extend_from_slice(&pack_skin(&[255; 64 * 64 * 4]));
        // As a multi-packet: 0xFF, one packet after its length.
        let mut multi = vec![0xFF, 1];
        let mut len = Writer::new();
        len.varint(w.data.len() as i32);
        multi.extend_from_slice(&len.data);
        multi.extend_from_slice(&w.data);
        let read: Vec<_> = plugin_messages(&multi).into_iter().map(textures).collect();
        let [Some((4, look))] = &read[..] else {
            panic!("{read:?}")
        };
        assert_eq!(look.cape, None);
        let Skin::Custom { rgba, slim } = &look.skin else {
            panic!()
        };
        assert!(*slim);
        assert_eq!(&rgba[..4], &[254, 255, 255, 255]);
        assert_eq!(request_textures(1, 2)[..4], [0xEE, 3, 1, 0]);
    }

    #[test]
    fn profile_data_carries_the_skin_and_cape() {
        let data = profile_data(Some((&[0; 64 * 64 * 4], true)), Some(&[0; 64 * 32 * 4])).unwrap();
        assert_eq!(&data[..3], &[0x07, 2, 7]);
        assert_eq!(&data[3..10], b"skin_v2");
        assert_eq!(&data[10..14], &[0x30, 0x02, 2, 1]);
        let cape = 10 + 2 + 12290;
        assert_eq!(&data[cape..cape + 8], b"\x07cape_v1");
        assert_eq!(&data[cape + 8..cape + 11], &[0x04, 0x96, 2]);
        assert_eq!(data.len(), cape + 10 + 1174);
        assert_eq!(profile_data(None, None), None);
    }
}
