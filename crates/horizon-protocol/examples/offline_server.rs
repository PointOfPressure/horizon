//! A tiny offline-mode Minecraft server for testing clients without a real one.
//!
//!   cargo run -p horizon-protocol --example offline_server -- [port] [motd] [mode]
//!
//! `mode` is `normal` (the default), `online` (login asks for a Mojang account,
//! as an online-mode server does), `kick` (disconnect the player a moment
//! after they join), `world` (send a small stepped, grassy flat world in
//! place of the empty chunk batch, so a client has something to draw) or
//! `transfer:PORT` (the world, then a transfer to the server on that port
//! after four seconds).
//!
//! It answers the server-list ping, accepts any player (no encryption, no
//! compression), runs configuration with no registries, then sends the play
//! state's first packets: Login, a teleport, an empty chunk batch, a chat
//! line, and a keep-alive every second. It prints each packet the client
//! sends in the play state, so a test can check what the client does.
//! It does not simulate a world.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};

use horizon_protocol::{
    buf::Reader,
    crypto::offline_uuid,
    frame,
    packets::{
        Empty, configuration as cfg, handshake,
        login::{self, GameProfile},
        play, status,
    },
};

fn send(stream: &mut TcpStream, body: &[u8]) -> std::io::Result<()> {
    stream.write_all(&frame::encode(body, None).expect("frames"))
}

/// The next packet: (id, payload), or None when the client has closed or a
/// timeout passed with nothing to read.
fn recv(stream: &mut TcpStream, buffer: &mut Vec<u8>) -> Option<(i32, Vec<u8>)> {
    loop {
        if let Some((prefix, len)) = frame::header(buffer).expect("a frame")
            && buffer.len() >= prefix + len
        {
            // No compression is negotiated: the frame is the body.
            let body: Vec<u8> = buffer.drain(..prefix + len).skip(prefix).collect();
            let mut reader = Reader::new(&body);
            let id = reader.varint().expect("an id");
            let start = reader.position();
            return Some((id, body[start..].to_vec()));
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Some((-1, Vec::new()));
            }
            Err(_) => return None,
        }
    }
}

/// The block state at a world position of the test world: bedrock, stone,
/// dirt and grass in steps of four blocks, with a red wool pillar and a
/// glowstone block at the spawn to find the way by.
fn world_block(x: i32, y: i32, z: i32) -> i32 {
    const AIR: i32 = 0;
    const STONE: i32 = 1;
    const GRASS: i32 = 9;
    const DIRT: i32 = 10;
    const BEDROCK: i32 = 88;
    const RED_WOOL: i32 = 2423;
    const BLUE_WOOL: i32 = 2420;
    const GLOWSTONE: i32 = 9099;
    if (4..=5).contains(&x) && (-7..=-6).contains(&z) && (64..72).contains(&y) {
        return if y == 71 { GLOWSTONE } else { RED_WOOL };
    }
    if (10..=11).contains(&x) && (-2..=-1).contains(&z) && (64..68).contains(&y) {
        return BLUE_WOOL;
    }
    let height = 62 + ((x >> 2) ^ (z >> 2)).rem_euclid(4);
    match y {
        -64 => BEDROCK,
        y if y > height => AIR,
        y if y == height => GRASS,
        y if y >= height - 3 => DIRT,
        _ => STONE,
    }
}

/// One column of the test world as a chunk packet, unlit.
fn world_chunk(cx: i32, cz: i32) -> play::LevelChunkWithLight {
    use horizon_protocol::chunk::{ChunkData, LightData, Paletted, Section, Strategy};
    let sections: Vec<Section> = (0..24)
        .map(|s| {
            let mut values = vec![0i32; 4096];
            for (i, value) in values.iter_mut().enumerate() {
                let (x, z, y) = ((i & 15) as i32, (i >> 4 & 15) as i32, (i >> 8) as i32);
                *value = world_block(cx * 16 + x, -64 + s * 16 + y, cz * 16 + z);
            }
            Section {
                non_empty: values.iter().filter(|&&v| v != 0).count() as i16,
                fluids: 0,
                states: Paletted::from_values(&values, Strategy::Blocks, 16),
                biomes: Paletted::from_values(&[0; 64], Strategy::Biomes, 0),
            }
        })
        .collect();
    play::LevelChunkWithLight {
        x: cx,
        z: cz,
        chunk: ChunkData {
            heightmaps: Vec::new(),
            buffer: ChunkData::from_sections(&sections),
            block_entities: Vec::new(),
        },
        light: LightData {
            sky_mask: Vec::new(),
            block_mask: Vec::new(),
            empty_sky_mask: Vec::new(),
            empty_block_mask: Vec::new(),
            sky: Vec::new(),
            block: Vec::new(),
        },
    }
}

fn component(text: &str) -> horizon_core::nbt::Tag {
    horizon_core::nbt::Tag::String(text.into())
}

fn serve(mut stream: TcpStream, motd: &str, mode: &str) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let mut buffer = Vec::new();
    let Some((id, payload)) = recv(&mut stream, &mut buffer) else {
        return Ok(());
    };
    let intention = match handshake::Serverbound::decode(id, &payload).expect("a handshake") {
        handshake::Serverbound::Intention(i) => i,
        _ => return Ok(()),
    };
    if intention.intent == handshake::STATUS {
        while let Some((id, payload)) = recv(&mut stream, &mut buffer) {
            match status::Serverbound::decode(id, &payload).expect("status") {
                status::Serverbound::StatusRequest(_) => {
                    let json = format!(
                        "{{\"version\":{{\"name\":\"26.4.1\",\"protocol\":{}}},\"players\":{{\"max\":20,\"online\":1}},\"description\":{{\"text\":{motd:?}}}}}",
                        horizon_protocol::PROTOCOL_VERSION
                    );
                    send(
                        &mut stream,
                        &status::Clientbound::StatusResponse(status::StatusResponse { json })
                            .encode(),
                    )?;
                }
                status::Serverbound::PingRequest(p) => {
                    send(&mut stream, &status::Clientbound::PongResponse(p).encode())?;
                    return Ok(());
                }
                status::Serverbound::Unknown(..) => {}
            }
        }
        return Ok(());
    }
    // Login.
    let Some((id, payload)) = recv(&mut stream, &mut buffer) else {
        return Ok(());
    };
    let name = match login::Serverbound::decode(id, &payload).expect("hello") {
        login::Serverbound::Hello(h) => h.name,
        _ => return Ok(()),
    };
    println!("login: {name} (protocol {})", intention.protocol);
    if mode == "online" {
        send(
            &mut stream,
            &login::Clientbound::Key(login::Key {
                salt: 1,
                server_id: String::new(),
                public_key: vec![0; 8],
                should_authenticate: true,
            })
            .encode(),
        )?;
        // Wait for the client to give up.
        while recv(&mut stream, &mut buffer).is_some_and(|(id, _)| id != -1) {}
        println!("closed");
        return Ok(());
    }
    send(
        &mut stream,
        &login::Clientbound::LoginFinished(login::LoginFinished {
            profile: GameProfile {
                uuid: offline_uuid(&name),
                name: name.clone(),
                properties: vec![],
            },
            session: 0,
            options: 0,
        })
        .encode(),
    )?;
    // LoginAcknowledged, then the client's configuration packets until it
    // has nothing more to say; we then finish configuration.
    let mut acknowledged = false;
    while !acknowledged {
        let Some((id, payload)) = recv(&mut stream, &mut buffer) else {
            return Ok(());
        };
        acknowledged = matches!(
            login::Serverbound::decode(id, &payload),
            Ok(login::Serverbound::LoginAcknowledged(_))
        );
    }
    send(
        &mut stream,
        &cfg::Clientbound::FinishConfiguration(Empty).encode(),
    )?;
    loop {
        let Some((id, payload)) = recv(&mut stream, &mut buffer) else {
            return Ok(());
        };
        match cfg::Serverbound::decode(id, &payload) {
            Ok(cfg::Serverbound::FinishConfiguration(_)) => break,
            Ok(other) => println!("config: {}", name_of_cfg(&other)),
            Err(e) => println!("config: undecodable ({e})"),
        }
    }
    // Play.
    stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    use play::Clientbound as C;
    send(
        &mut stream,
        &C::Login(play::Login {
            player_id: 1,
            hardcore: false,
            levels: vec!["minecraft:overworld".into()],
            max_players: 20,
            chunk_radius: 8,
            simulation_distance: 8,
            reduced_debug_info: false,
            show_death_screen: true,
            limited_crafting: false,
            spawn: play::SpawnInfo {
                dimension_type: 0,
                dimension: "minecraft:overworld".into(),
                game_type: 1,
                previous_game_type: None,
                flat: true,
                last_death: None,
                portal_cooldown: 0,
                sea_level: 63,
            },
            online_mode: false,
            enforces_secure_chat: false,
        })
        .encode(),
    )?;
    send(
        &mut stream,
        &C::PlayerPosition(play::PlayerPosition {
            teleport: 7,
            position: [8.5, 64.0, -3.5],
            delta: [0.0; 3],
            yaw: 90.0,
            pitch: 10.0,
            relatives: 0,
        })
        .encode(),
    )?;
    send(&mut stream, &C::ChunkBatchStart(Empty).encode())?;
    let mut sent = 0;
    if mode == "world" || mode.starts_with("transfer") {
        send(
            &mut stream,
            &C::SetChunkCacheCenter(play::SetChunkCacheCenter { x: 0, z: -1 }).encode(),
        )?;
        send(
            &mut stream,
            &C::SetTime(play::SetTime {
                game_time: 6000,
                clocks: vec![play::ClockState {
                    clock: 0,
                    total_ticks: 6000,
                    partial_tick: 0.0,
                    rate: 1.0,
                }],
            })
            .encode(),
        )?;
        for cx in -8..=8 {
            for cz in -9..=7 {
                send(
                    &mut stream,
                    &C::LevelChunkWithLight(world_chunk(cx, cz)).encode(),
                )?;
                sent += 1;
            }
        }
    }
    send(
        &mut stream,
        &C::ChunkBatchFinished(play::ChunkBatchFinished { size: sent }).encode(),
    )?;
    send(
        &mut stream,
        &C::SystemChat(play::SystemChat {
            content: component(&format!("Welcome, {name}!")),
            overlay: false,
        })
        .encode(),
    )?;
    let mut keep_alive = 0i64;
    let mut ticks = 0u32;
    let joined_at = std::time::Instant::now();
    let mut last_keep_alive = std::time::Instant::now();
    let mut kicked = false;
    loop {
        // `transfer:PORT`: send the player on to the server on that port.
        if let Some(port) = mode.strip_prefix("transfer:")
            && !kicked
            && joined_at.elapsed() > Duration::from_secs(4)
        {
            kicked = true;
            send(
                &mut stream,
                &C::Transfer(cfg::Transfer {
                    host: "127.0.0.1".into(),
                    port: port.parse().unwrap_or(25574),
                    properties: Vec::new(),
                })
                .encode(),
            )?;
            println!("transferred to {port}");
        }
        if mode == "kick" && !kicked && joined_at.elapsed() > Duration::from_secs(1) {
            kicked = true;
            send(
                &mut stream,
                &C::Disconnect(cfg::Disconnect {
                    reason: component("Kicked for testing"),
                })
                .encode(),
            )?;
            println!("kicked");
        }
        if last_keep_alive.elapsed() >= Duration::from_secs(1) {
            last_keep_alive = std::time::Instant::now();
            keep_alive += 1;
            send(
                &mut stream,
                &C::KeepAlive(cfg::KeepAlive { id: keep_alive }).encode(),
            )?;
            println!("sent keep-alive {keep_alive}");
        }
        match recv(&mut stream, &mut buffer) {
            None => {
                println!("closed");
                return Ok(());
            }
            Some((-1, _)) => {}
            Some((id, payload)) => match play::Serverbound::decode(id, &payload) {
                // Many of these: print the first, then every 20th.
                Ok(play::Serverbound::ClientTickEnd(_)) => {
                    ticks += 1;
                    if ticks == 1 || ticks % 20 == 0 {
                        println!("play: ClientTickEnd x{ticks}");
                    }
                }
                Ok(other) => println!("play: {}", name_of_play(&other)),
                Err(e) => println!("play: undecodable ({e})"),
            },
        }
    }
}

fn name_of_cfg(p: &cfg::Serverbound) -> String {
    format!("{p:?}").chars().take(80).collect()
}

fn name_of_play(p: &play::Serverbound) -> String {
    format!("{p:?}").chars().take(120).collect()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|p| p.parse().ok()).unwrap_or(25571);
    let motd = args.next().unwrap_or_else(|| "Offline test server".into());
    let mode = args.next().unwrap_or_else(|| "normal".into());
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("listen");
    println!("offline test server on 127.0.0.1:{port}");
    for stream in listener.incoming().flatten() {
        let (motd, mode) = (motd.clone(), mode.clone());
        std::thread::spawn(move || {
            if let Err(e) = serve(stream, &motd, &mode) {
                println!("connection ended: {e}");
            }
        });
    }
}
