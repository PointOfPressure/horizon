//! Log into a server in offline mode and decode everything it sends for a few
//! seconds, reporting packet counts and any decode failures. A differential
//! check of the codecs against a real vanilla server:
//!
//!     cargo run -p horizon-protocol --example protocol_probe -- 127.0.0.1:25565 [seconds] [registries.json]
//!
//! `HORIZON_PROBE_VERSION=<release>` joins a server on an older release through the protocol adapter.
//! Append `--server-protocol 772` to exercise the experimental adapter against a vanilla 1.21.8 server.
use horizon_protocol::{
    PROTOCOL_VERSION, State,
    buf::{Reader, Writer},
    connection::Connection,
    ids,
    packets::{Empty, configuration as cfg, handshake, login, play},
    registry::{Builtin, Dynamic, ceil_log2},
    servers::parse_address,
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// An item the server put in a slot, by its name in the pinned registry (given as the third argument).
fn report_item(
    builtin: &Option<Builtin>,
    slot: i32,
    stack: &Option<horizon_protocol::item::Stack>,
) {
    if let Some(stack) = stack {
        let name = builtin
            .as_ref()
            .and_then(|b| b.get("minecraft:item")?.name(stack.item))
            .unwrap_or("?");
        println!("item {name} x{} slot {slot}", stack.count);
    }
}

/// Prints the library's warnings, such as a packet the adapter could not translate (it then goes on as it came).
struct Warnings;
impl log::Log for Warnings {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            println!("warning: {}", record.args());
        }
    }
    fn flush(&self) {}
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = log::set_logger(&Warnings).map(|()| log::set_max_level(log::LevelFilter::Warn));
    let mut args: Vec<String> = std::env::args().collect();
    let suggestions = args
        .iter()
        .position(|s| s == "--suggestions")
        .is_some_and(|at| {
            args.remove(at);
            true
        });
    let version = if let Some(at) = args.iter().position(|s| s == "--server-protocol") {
        args.remove(at);
        let protocol: i32 = args
            .get(at)
            .ok_or("--server-protocol needs a number")?
            .parse()?;
        args.remove(at);
        Some(
            horizon_protocol::adapter::ServerVersion::from_protocol(protocol)
                .ok_or("unsupported server protocol")?,
        )
    } else if let Ok(name) = std::env::var("HORIZON_PROBE_VERSION") {
        // A release name: the server runs that release, as when Horizon joins an older server.
        Some(
            horizon_protocol::adapter::ServerVersion::ALL
                .into_iter()
                .find(|v| v.name() == name)
                .ok_or("Horizon has no translation for that release")?,
        )
    } else {
        None
    };
    let (host, port) =
        parse_address(args.get(1).map_or("127.0.0.1", String::as_str)).ok_or("bad address")?;
    let seconds: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let builtin = args
        .get(3)
        .map(|p| Builtin::load(std::path::Path::new(p)))
        .transpose()?;
    let mut c = Connection::connect(&host, port, Duration::from_secs(5))?;
    c.reader.set_read_timeout(Some(Duration::from_secs(10)))?;
    if let Some(version) = version {
        c.adapt(version);
        println!(
            "speaking {} (protocol {}) through the adapter",
            version.name(),
            version.protocol()
        );
    }
    c.send(
        &handshake::Serverbound::Intention(handshake::Intention {
            protocol: PROTOCOL_VERSION,
            host: host.clone(),
            port,
            intent: handshake::LOGIN,
        })
        .encode(),
    )?;
    let name = "HorizonProbe";
    c.send(
        &login::Serverbound::Hello(login::ServerHello {
            name: name.into(),
            uuid: horizon_protocol::crypto::offline_uuid(name),
        })
        .encode(),
    )?;
    let mut threshold = None;
    loop {
        let (id, payload) = c.recv()?;
        // An older server compresses as soon as it says so, and its login_finished has no options.
        if version.is_some() {
            use horizon_protocol::{
                buf::{Codec, Reader},
                ids::login::clientbound as cb,
            };
            let mut r = Reader::new(&payload);
            match id {
                cb::SETUP_COMPRESSION => c.set_compression(r.varint()?),
                cb::LOGIN_FINISHED => {
                    let profile = login::GameProfile::read(&mut r)?;
                    println!(
                        "logged in as {} {}",
                        profile.name,
                        horizon_protocol::crypto::uuid_string(profile.uuid)
                    );
                    c.send(&login::Serverbound::LoginAcknowledged(Empty).encode())?;
                    break;
                }
                cb::LOGIN_DISCONNECT => {
                    return Err(login::Disconnect::read(&mut r)?.reason_json.into());
                }
                other => println!("login: packet {other}"),
            }
            continue;
        }
        match login::Clientbound::decode(id, &payload)? {
            login::Clientbound::SetupCompression(t) => threshold = Some(t.threshold),
            login::Clientbound::LoginFinished(p) => {
                println!(
                    "logged in as {} {}",
                    p.profile.name,
                    horizon_protocol::crypto::uuid_string(p.profile.uuid)
                );
                // LoginFinished's options turn compression on around the acknowledgement.
                horizon_protocol::login_client::apply_connection_options(
                    &mut c,
                    p.options,
                    threshold,
                    None,
                    &login::Serverbound::LoginAcknowledged(Empty).encode(),
                )?;
                break;
            }
            login::Clientbound::Disconnect(p) => return Err(p.reason_json.into()),
            other => println!("login: {other:?}"),
        }
    }
    c.send(&cfg::Serverbound::ClientInformation(cfg::ClientInformation::new(8)).encode())?;
    let mut registries = Dynamic::default();
    let mut decode_errors = 0;
    loop {
        let (id, payload) = c.recv()?;
        match cfg::Clientbound::decode(id, &payload) {
            Ok(cfg::Clientbound::SelectKnownPacks(p)) => {
                println!("known packs offered: {:?}", p.packs);
                c.send(
                    &cfg::Serverbound::SelectKnownPacks(cfg::SelectKnownPacks { packs: vec![] })
                        .encode(),
                )?;
            }
            Ok(cfg::Clientbound::RegistryData(p)) => {
                println!("registry {} ({} entries)", p.registry, p.entries.len());
                registries.add(p);
            }
            Ok(cfg::Clientbound::KeepAlive(p)) => {
                c.send(&cfg::Serverbound::KeepAlive(p).encode())?
            }
            Ok(cfg::Clientbound::Ping(p)) => c.send(&cfg::Serverbound::Pong(p).encode())?,
            Ok(cfg::Clientbound::CodeOfConduct(_)) => {
                c.send(&cfg::Serverbound::AcceptCodeOfConduct(Empty).encode())?
            }
            Ok(cfg::Clientbound::FinishConfiguration(_)) => {
                c.send(&cfg::Serverbound::FinishConfiguration(Empty).encode())?;
                break;
            }
            Ok(cfg::Clientbound::Disconnect(p)) => return Err(format!("{:?}", p.reason).into()),
            Ok(cfg::Clientbound::UpdateTags(p)) => {
                println!("tags for {} registries", p.registries.len())
            }
            Ok(other) => println!(
                "configuration: {}",
                ids::name(
                    State::Configuration,
                    horizon_protocol::Direction::Clientbound,
                    other.id()
                )
                .unwrap_or("?")
            ),
            Err(e) => {
                decode_errors += 1;
                println!("configuration decode error in {id}: {e}");
            }
        }
    }
    let biome_bits = ceil_log2(registries.len("minecraft:worldgen/biome"));
    let mut counts: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    let mut entity_types: BTreeMap<String, u32> = BTreeMap::new();
    let mut dimension = registries.dimension(0);
    let start = Instant::now();
    // HORIZON_PROBE_WALK=1: act as a player, 20 times a second: walk in a circle, jump, swing an arm, end every
    // tick, and count how often the server puts the player back (a rubber band) and how late and slow the
    // client runs. The summary line starts with "stability:".
    let walk = std::env::var_os("HORIZON_PROBE_WALK").is_some();
    let mut suggestion_sent = false;
    let mut suggestion_received = false;
    c.reader
        .set_read_timeout(Some(Duration::from_millis(if walk { 4 } else { 500 })))?;
    let tick_every = Duration::from_millis(50);
    let mut next_tick = Instant::now() + tick_every;
    let mut body: Option<([f64; 3], f64, f64)> = None; // position, ground height, vertical speed
    let (mut walked, mut teleports, mut punches, mut jumps) = (0u32, 0u32, 0u32, 0u32);
    let (mut worst_late, mut worst_packet) = (Duration::ZERO, Duration::ZERO);
    let mut ticks = 0;
    while start.elapsed() < Duration::from_secs(seconds) {
        if walk && Instant::now() >= next_tick {
            worst_late = worst_late.max(Instant::now() - next_tick);
            next_tick += tick_every;
            if let Some((pos, ground, vy)) = body.as_mut() {
                let t = f64::from(walked);
                // Walk at 4 blocks a second in a circle; jump every 30 ticks with vanilla's arc (0.42 up,
                // gravity 0.08, drag 0.98).
                pos[0] += 0.2 * (t * 0.05).cos();
                pos[2] += 0.2 * (t * 0.05).sin();
                if walked % 30 == 0 {
                    *vy = 0.42;
                    jumps += 1;
                }
                if *vy != 0.0 || pos[1] > *ground {
                    pos[1] += *vy;
                    *vy = (*vy - 0.08) * 0.98;
                    if pos[1] <= *ground {
                        pos[1] = *ground;
                        *vy = 0.0;
                    }
                }
                let on_ground = pos[1] <= *ground;
                c.send(
                    &play::Serverbound::MovePlayerPosRot(play::MovePlayerPosRot {
                        x: pos[0],
                        y: pos[1],
                        z: pos[2],
                        yaw: (walked as f32 * 3.0) % 360.0,
                        pitch: 0.0,
                        flags: u8::from(on_ground),
                    })
                    .encode(),
                )?;
                if walked % 8 == 0 {
                    c.send(&play::Serverbound::Punch(Empty).encode())?;
                    punches += 1;
                }
                c.send(&play::Serverbound::ClientTickEnd(Empty).encode())?;
                walked += 1;
            }
        }
        let asked = Instant::now();
        let (id, payload) = match c.recv() {
            Ok(p) => p,
            Err(e) if e.is_timed_out() => {
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        worst_packet = worst_packet.max(asked.elapsed().saturating_sub(Duration::from_millis(4)));
        if suggestions && !suggestion_sent && start.elapsed() >= Duration::from_secs(6) {
            let mut w = Writer::new();
            w.varint(ids::play::serverbound::COMMAND_SUGGESTION);
            w.varint(764);
            w.string("/execute as @e[");
            c.send(&w.data)?;
            suggestion_sent = true;
        }
        if suggestions && id == ids::play::clientbound::COMMAND_SUGGESTIONS {
            let mut r = Reader::new(&payload);
            let request = r.varint()?;
            r.varint()?; // replacement start
            r.varint()?; // replacement length
            let count = r.count(65536)?;
            let mut tooltips = 0;
            for _ in 0..count {
                r.string(32767)?;
                if r.bool()? {
                    r.nbt()?;
                    tooltips += 1;
                }
            }
            if r.remaining() != 0 {
                return Err("trailing command suggestion bytes".into());
            }
            if request == 764 && count > 0 && tooltips > 0 {
                suggestion_received = true;
                println!("command_suggestions_validated {count} {tooltips}");
            }
        }
        let name =
            ids::name(State::Play, horizon_protocol::Direction::Clientbound, id).unwrap_or("?");
        let entry = counts.entry(name).or_default();
        entry.0 += 1;
        match play::Clientbound::decode(id, &payload) {
            Ok(packet) => match packet {
                play::Clientbound::Login(p) => {
                    dimension = registries.dimension(p.spawn.dimension_type);
                    println!(
                        "login: entity {} in {} ({:?})",
                        p.player_id, p.spawn.dimension, dimension
                    );
                    c.send(&play::Serverbound::PlayerLoaded(Empty).encode())?;
                }
                play::Clientbound::Respawn(p) => {
                    dimension = registries.dimension(p.spawn.dimension_type);
                    c.send(&play::Serverbound::PlayerLoaded(Empty).encode())?;
                }
                play::Clientbound::KeepAlive(p) => {
                    c.send(&play::Serverbound::KeepAlive(p).encode())?
                }
                play::Clientbound::Ping(p) => c.send(&play::Serverbound::Pong(p).encode())?,
                play::Clientbound::PlayerPosition(p) => {
                    if body.is_some() {
                        teleports += 1;
                    }
                    body = Some((p.position, p.position[1], 0.0));
                    println!("position {:?} teleport {}", p.position, p.teleport);
                    let [x, y, z] = p.position;
                    c.send(
                        &play::Serverbound::AcceptTeleportation(play::AcceptTeleportation {
                            id: p.teleport,
                            x,
                            y,
                            z,
                            yaw: p.yaw,
                            pitch: p.pitch,
                        })
                        .encode(),
                    )?;
                    // One position per client tick: end the tick like the client.
                    c.send(&play::Serverbound::ClientTickEnd(Empty).encode())?;
                }
                play::Clientbound::ChunkBatchFinished(_) => {
                    c.send(
                        &play::Serverbound::ChunkBatchReceived(play::ChunkBatchReceived {
                            chunks_per_tick: 50.0,
                        })
                        .encode(),
                    )?;
                    ticks += 1;
                }
                play::Clientbound::LevelChunkWithLight(p) => {
                    if let Err(e) = p.chunk.sections(dimension.sections(), 16, biome_bits) {
                        println!("chunk {} {} sections: {e}", p.x, p.z);
                        entry.1 += 1;
                        decode_errors += 1;
                    }
                }
                play::Clientbound::AddEntity(p) => {
                    let kind = builtin
                        .as_ref()
                        .and_then(|b| b.get("minecraft:entity_type")?.name(p.kind))
                        .unwrap_or("?");
                    *entity_types.entry(kind.to_owned()).or_default() += 1;
                    if counts.get("add_entity").is_some_and(|c| c.0 < 4) {
                        println!("entity {} {kind} at {:?}", p.id, p.position);
                    }
                }
                play::Clientbound::RecipeBookAdd(p) => {
                    println!("recipes {} replace={}", p.entries.len(), p.replace)
                }
                play::Clientbound::ContainerSetSlot(p) => {
                    report_item(&builtin, i32::from(p.slot), &p.item)
                }
                play::Clientbound::BlockUpdate(p) => {
                    println!("block {} {} {} {}", p.pos[0], p.pos[1], p.pos[2], p.state)
                }
                play::Clientbound::SectionBlocksUpdate(p) => {
                    // Each change: the state id above 12 bits of position in the section (x, z, y of 4 bits).
                    for change in &p.changes {
                        let (state, local) = (change >> 12, (change & 0xfff) as i32);
                        println!(
                            "block {} {} {} {state}",
                            p.section[0] * 16 + ((local >> 8) & 15),
                            p.section[1] * 16 + (local & 15),
                            p.section[2] * 16 + ((local >> 4) & 15),
                        );
                    }
                }
                play::Clientbound::SetPlayerInventory(p) => report_item(&builtin, p.slot, &p.item),
                play::Clientbound::ContainerSetContent(p) => {
                    for (slot, item) in p.items.iter().enumerate() {
                        report_item(&builtin, slot as i32, item);
                    }
                }
                play::Clientbound::SystemChat(p) => println!(
                    "chat: {}",
                    horizon_protocol::text::plain(&p.content, &Default::default())
                ),
                play::Clientbound::Disconnect(p) => {
                    return Err(format!("disconnected: {:?}", p.reason).into());
                }
                _ => {}
            },
            Err(e) => {
                entry.1 += 1;
                decode_errors += 1;
                if entry.1 <= 2 {
                    println!("decode error in {name} ({} bytes): {e}", payload.len());
                }
            }
        }
    }
    println!("{ticks} chunk batches");
    if walk {
        println!(
            "stability: {walked} ticks walked, {jumps} jumps, {punches} swings, {teleports} rubber bands, \
             worst tick lateness {} ms, slowest packet {} ms",
            worst_late.as_millis(),
            worst_packet.as_millis()
        );
    }
    for (kind, count) in entity_types {
        println!("entity_type {kind} {count}");
    }
    for (name, (n, errors)) in counts {
        println!(
            "{name:32} {n:6} {}",
            if errors > 0 {
                format!("{errors} ERRORS")
            } else {
                String::new()
            }
        );
    }
    if decode_errors > 0 {
        return Err(format!("{decode_errors} packet/chunk decode failures").into());
    }
    if suggestions && !suggestion_received {
        return Err("command suggestion request had no validated tooltip response".into());
    }
    Ok(())
}
