//! The game's connection to a server, in the browser: what
//! `horizon_client::net`'s network thread does (login, configuration, then the
//! play packets handed to the game), as a task that awaits its transport
//! instead of blocking a socket. The transport is the WebSocket to the proxy
//! (or an Eaglercraft server), or for single player the memory pipe to the
//! integrated server, whose task `crate::local` polls.
//!
//! The game sends through `Session`, which queues the encoded packets; this
//! task sends them. Only offline-mode servers can be joined: an online-mode
//! server wants the player's Mojang account to vouch for them, which a web page
//! cannot ask for.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::Receiver,
};

use horizon_client::net::{
    Cookies, Event, Reason, WebConnect, brand,
    ingress::{Producer, Refusal},
    receive_brand, status, tr,
};
use horizon_world::item_defaults::ItemData;
use horizon_protocol::{
    PROTOCOL_VERSION,
    adapter::{ServerVersion, Session as Adapter, session::LegacyHello},
    buf::{Codec, Reader, Writer},
    ids,
    crypto::{
        KeyExchange, OPTION_ENCRYPTION, Peer, SessionInfo, SessionKeys, generate_secret, offline_uuid,
        public_key_from_der,
    },
    payload_negotiation::{self, Negotiation},
    packets::{Empty, configuration as cfg, handshake, login, play},
    registry::Dynamic,
    rsa::RsaPublicKey,
    text::Language,
};

use crate::net::{Connection, RecvError};

/// Shown for a server that wants the player's Mojang account.
const ONLINE_MODE: &str = "This server is in online mode, which needs a Mojang account. \
    The browser client can only join servers with online-mode=false.";
/// How long to wait for the server during login and configuration.
const HANDSHAKE_WAIT_MS: i32 = 30_000;
/// How long a wait for a packet lasts, so queued packets leave promptly.
const POLL_MS: i32 = 8;

/// Run the connection the game asked for, in the background: single
/// player's on `crate::local`'s pumps, the others on the browser's event loop.
pub fn start(mut request: WebConnect) {
    let local = request.local.take();
    let is_local = local.is_some();
    let task = async move {
        let send = request.send.clone();
        let result = match local {
            Some(pipe) => {
                let c = Connection::local(pipe);
                join(request, c, "local".to_owned(), 0, ServerVersion::Current).await
            }
            None => connect(request).await,
        };
        let from_server = result.is_ok();
        let reason = result.unwrap_or_else(|e| e);
        deliver(
            &send,
            is_local,
            Event::Disconnected {
                reason: reason.text,
                key: reason.key,
                from_server,
                exception: None,
            },
        )
        .await;
    };
    if is_local {
        crate::local::spawn(task);
    } else {
        wasm_bindgen_futures::spawn_local(task);
    }
}

/// Hand the game an event. Its queue is bounded and the page has one thread, so a full queue is waited
/// out rather than the event dropped: the integrated server's connection (`local`) yields to the next pump,
/// the others to the browser. False once the game has stopped listening.
async fn deliver(send: &Producer<Event>, local: bool, mut event: Event) -> bool {
    loop {
        match send.send(event) {
            Ok(()) => return true,
            Err(refused) if refused.reason == Refusal::Closed => return false,
            Err(refused) => event = refused.value,
        }
        if local {
            crate::local::YieldOnce::default().await;
        } else {
            crate::game_app::sleep(POLL_MS).await;
        }
    }
}

/// What every step of the connection shares.
struct Link {
    c: Connection,
    send: Producer<Event>,
    outgoing: Receiver<Vec<u8>>,
    configuring: Arc<AtomicBool>,
    play_epoch: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    cookies: Cookies,
    lang: Arc<Language>,
    resources: Arc<ItemData>,
    far: Arc<horizon_client::lod_net::Inbox>,
    /// Renumbers and translates the packets of a server on an older release (horizon_protocol::adapter);
    /// `None` for a server on this game's own version.
    adapter: Option<Arc<Adapter>>,
}

impl Link {
    /// [`deliver`] on this connection.
    async fn deliver(&self, event: Event) -> bool {
        deliver(&self.send, self.c.is_local(), event).await
    }

    /// Send one packet body, as the server's release numbers it.
    fn send_body(&mut self, body: &[u8]) -> Result<(), String> {
        let Some(adapter) = self.adapter.clone() else {
            return self.c.send(body);
        };
        if let Some(body) = adapter.serverbound(body).map_err(|e| e.to_string())? {
            self.c.send(&body)?;
        }
        for extra in adapter.take_outgoing() {
            self.c.send(&extra)?;
        }
        Ok(())
    }

    /// Send what the game queued.
    fn flush(&mut self) -> Result<(), String> {
        let queued: Vec<Vec<u8>> = self.outgoing.try_iter().collect();
        for body in queued {
            self.send_body(&body)?;
        }
        if self.c.is_eagler() {
            // The skins the game wants of other players, asked of the plugin.
            for request in crate::eagler::take_requests() {
                self.c.send(&request)?;
            }
        }
        Ok(())
    }

    /// The next packet, sending the game's packets while waiting. `limit_ms`
    /// is how long the server may stay silent; the integrated server is never
    /// waited on by the clock (it runs only when the page runs it).
    async fn recv(&mut self, limit_ms: Option<i32>) -> Result<(i32, Vec<u8>), String> {
        let mut waited = 0;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("Disconnected".to_owned());
            }
            self.flush()?;
            // A packet the translation made while handling an earlier one comes first.
            if let Some(packet) = self.adapter.as_ref().and_then(|a| a.next_incoming()) {
                return Ok(packet);
            }
            match self.c.recv(Some(POLL_MS)).await {
                Ok((id, payload)) => match self.adapter.clone() {
                    None => return Ok((id, payload)),
                    Some(adapter) => {
                        // `None`: Horizon knows no such packet, so it is dropped.
                        if let Some(packet) = adapter
                            .clientbound(id, payload)
                            .map_err(|e| e.to_string())?
                        {
                            return Ok(packet);
                        }
                    }
                },
                Err(RecvError::Timeout) => {
                    if !self.c.is_local() {
                        waited += POLL_MS;
                    }
                    if limit_ms.is_some_and(|limit| waited >= limit) {
                        return Err("Timed out".to_owned());
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    fn reply(&mut self, body: &[u8]) -> Result<(), Reason> {
        self.send_body(body).map_err(Reason::plain)
    }
}

/// The whole connection to a server address. Ok: why it ended for good (the
/// server's reason, or a refusal no retry fixes); Err: the connection failed.
async fn connect(request: WebConnect) -> Result<Reason, Reason> {
    let Some(target) = crate::net::Target::parse(&request.address) else {
        return Err(Reason::keyed_arg(
            "horizon.multiplayer.invalid_address",
            &request.lang,
            &request.address,
        ));
    };
    let (host, port) = (target.host.clone(), target.port);
    status(&request.send, &tr(&request.lang, "connect.connecting"));
    let version = server_release(&request.address).await;
    let c = Connection::connect_target(&target)
        .await
        .map_err(Reason::plain)?;
    join(request, c, host, port, version).await
}

/// The release the server runs, when Horizon is to translate it: the one the launcher's Version box named,
/// else (Auto) the one its status ping reports, as the desktop game does (`net::older_server`). The pinned
/// version, an unknown release, a failed ping or the setting off all give `Current`: no translation.
async fn server_release(address: &str) -> ServerVersion {
    if !crate::net::older_servers() {
        return ServerVersion::Current;
    }
    let chosen = crate::net::server_version();
    if !chosen.is_empty() {
        return ServerVersion::from_name(&chosen).unwrap_or(ServerVersion::Current);
    }
    let Ok((reply, _)) = crate::net::ping(address, std::time::Duration::from_secs(5)).await else {
        return ServerVersion::Current;
    };
    reply["version"]["protocol"]
        .as_i64()
        .and_then(|p| i32::try_from(p).ok())
        .and_then(ServerVersion::from_protocol)
        .unwrap_or(ServerVersion::Current)
}

/// Log in over `c`, configure and play, as `horizon_client::net::run` does.
async fn join(
    request: WebConnect,
    c: Connection,
    host: String,
    port: u16,
    version: ServerVersion,
) -> Result<Reason, Reason> {
    let WebConnect {
        name,
        info,
        lang,
        send,
        outgoing,
        configuring,
        play_epoch,
        cancel,
        cookies,
        transferred,
        resources,
        far,
        adapter: shared_adapter,
        ..
    } = request;
    // An Eaglercraft server and the memory pipe to the integrated server speak this game's own protocol.
    let adapter = (version != ServerVersion::Current && !c.is_eagler() && !c.is_local())
        .then(|| Arc::new(Adapter::new(version)));
    if let Some(a) = &adapter {
        let _ = shared_adapter.set(a.clone());
    }
    let mut link = Link {
        c,
        send,
        outgoing,
        configuring,
        play_epoch,
        cancel,
        cookies,
        lang,
        resources,
        far,
        adapter,
    };
    let profile = if link.c.is_eagler() {
        // An Eaglercraft server's plugin makes the handshake, login start and
        // login acknowledgement itself: the client talks its own login.
        match crate::eagler::login(&mut link.c, &name).await {
            Ok((name, uuid)) => login::GameProfile {
                uuid,
                name,
                properties: Vec::new(),
            },
            Err(reason_json) => return Ok(Reason::component(&reason_json, &link.lang)),
        }
    } else {
        match vanilla_login(&mut link, &name, &host, port, transferred).await? {
            Ok(profile) => profile,
            Err(reason) => return Ok(reason),
        }
    };
    status(&link.send, &tr(&link.lang, "connect.joining"));
    link.reply(&cfg::Serverbound::ClientInformation(info).encode())?;
    link.reply(
        &cfg::Serverbound::CustomPayload(cfg::CustomPayload {
            channel: "minecraft:brand".into(),
            data: brand(),
        })
        .encode(),
    )?;
    let registries = configure(&mut link).await?;
    link.deliver(Event::Joined {
        registries: Arc::new(registries),
        uuid: profile.uuid,
        name: profile.name,
    }).await;
    receive_play(&mut link).await
}

/// The play state, until the server or the player ends it.
async fn receive_play(link: &mut Link) -> Result<Reason, Reason> {
    loop {
        let (id, payload) = link.recv(None).await.map_err(Reason::plain)?;
        let packet = match play::Clientbound::decode(id, &payload) {
            Ok(p) => p,
            Err(err) => {
                let name = horizon_protocol::ids::name(
                    horizon_protocol::State::Play,
                    horizon_protocol::Direction::Clientbound,
                    id,
                )
                .unwrap_or("?");
                link.deliver(Event::DecodeError(format!("{name}: {err}"))).await;
                continue;
            }
        };
        match packet {
            play::Clientbound::KeepAlive(k) => {
                link.reply(&play::Serverbound::KeepAlive(k).encode())?
            }
            play::Clientbound::BundleDelimiter(_) => {}
            play::Clientbound::ResourcePackPush(p) => {
                link.deliver(Event::PackPush(p)).await;
            }
            play::Clientbound::ResourcePackPop(p) => {
                link.deliver(Event::PackPop(p.id)).await;
            }
            play::Clientbound::StartConfiguration(_) => {
                // What the game queued for the old world is refused until it answers this epoch.
                let epoch = link.play_epoch.fetch_add(1, Ordering::AcqRel) + 1;
                link.deliver(Event::Reconfiguring).await;
                link.reply(&play::Serverbound::ConfigurationAcknowledged(Empty).encode())?;
                link.configuring.store(true, Ordering::Relaxed);
                let registries = configure(link).await?;
                link.deliver(Event::Reconfigured(epoch, Arc::new(registries))).await;
            }
            play::Clientbound::CookieRequest(q) => {
                let payload = link.cookies.lock().unwrap().get(&q.key).cloned();
                link.reply(
                    &play::Serverbound::CookieResponse(cfg::CookieResponse {
                        key: q.key,
                        payload,
                    })
                    .encode(),
                )?;
            }
            play::Clientbound::StoreCookie(p) => {
                link.cookies.lock().unwrap().insert(p.key, p.payload);
            }
            play::Clientbound::ServerLinks(p) => {
                link.deliver(Event::ServerLinks(p.links)).await;
            }
            play::Clientbound::Transfer(p) => {
                link.deliver(Event::Transfer {
                    host: p.host,
                    port: p.port,
                }).await;
                return Ok(Reason::keyed("disconnect.transfer", &link.lang));
            }
            play::Clientbound::Disconnect(d) => return Ok(Reason::tag(&d.reason, &link.lang)),
            play::Clientbound::CustomPayload(p) if p.channel == "minecraft:brand" => {
                receive_brand(&p, &link.send);
            }
            // A far tile, straight to the sampler waiting for it.
            play::Clientbound::CustomPayload(p)
                if p.channel == horizon_client::lod_net::CHANNEL =>
            {
                link.far.deliver(p.data);
            }
            other => {
                if !link.deliver(Event::Packet(Box::new(other))).await {
                    return Ok(Reason::plain("Disconnected"));
                }
            }
        }
    }
}

/// The configuration phase: registries, tags and known packs until the
/// server finishes it (ClientConfigurationPacketListenerImpl), answered as
/// `horizon_client::net::configure` answers.
async fn configure(link: &mut Link) -> Result<Dynamic, Reason> {
    let mut registries = Dynamic::default();
    let mut content_verified = false;
    // A page registers no payload channels, but a Horizon server waits for the offer.
    let mut negotiation = Negotiation::new(Default::default());
    horizon_client::datapack_net::clear_received();
    loop {
        let (id, payload) = link
            .recv(Some(HANDSHAKE_WAIT_MS))
            .await
            .map_err(Reason::plain)?;
        let packet =
            cfg::Clientbound::decode(id, &payload).map_err(|e| Reason::plain(e.to_string()))?;
        match packet {
            cfg::Clientbound::KeepAlive(k) => {
                link.reply(&cfg::Serverbound::KeepAlive(k).encode())?
            }
            cfg::Clientbound::CustomPayload(p) if p.channel == payload_negotiation::CHANNEL => {
                let control = payload_negotiation::Control::decode(&p.data)
                    .map_err(|e| Reason::plain(e.to_string()))?;
                if let Some(control) = negotiation
                    .receive(control)
                    .map_err(|e| Reason::plain(e.to_string()))?
                {
                    link.reply(&negotiation_reply(control)?)?;
                }
            }
            cfg::Clientbound::CustomPayload(p)
                if p.channel == horizon_client::content_identity::CHANNEL =>
            {
                let mismatch =
                    || Reason::plain(horizon_client::content_identity::MISMATCH.to_string());
                let hash = horizon_client::content_identity::identity(
                    link.resources.root(),
                    link.resources.defaults(),
                )
                .map_err(|_| mismatch())?;
                content_verified = horizon_client::content_identity::decode_payload(&p.data)
                    .map_err(|e| Reason::plain(e.to_string()))?
                    == Some(hash);
                link.reply(
                    &cfg::Serverbound::CustomPayload(cfg::CustomPayload {
                        channel: horizon_client::content_identity::CHANNEL.into(),
                        data: hash.to_vec(),
                    })
                    .encode(),
                )?;
            }
            cfg::Clientbound::CustomPayload(p) if horizon_client::viewed_levels_net::asked(&p) => {
                let answer = horizon_client::viewed_levels_net::answer(&p.data)
                    .map_err(Reason::plain)?;
                link.reply(&answer.encode())?;
            }
            cfg::Clientbound::CustomPayload(p) if horizon_client::menu_extra_net::asked(&p) => {
                let answer =
                    horizon_client::menu_extra_net::answer(&p.data).map_err(Reason::plain)?;
                link.reply(&answer.encode())?;
                registries.menu_extra_revision = horizon_protocol::menu_extra::REVISION;
            }
            cfg::Clientbound::CustomPayload(p)
                if p.channel == horizon_client::datapack_net::CHANNEL =>
            {
                horizon_client::datapack_net::accept_chunk(&p.data).map_err(Reason::plain)?;
            }
            cfg::Clientbound::CustomPayload(p) => {
                // Horizon servers use the client brand to negotiate their
                // extensions, announced once the server says it is Horizon.
                if p.channel == "minecraft:brand"
                    && horizon_protocol::buf::Reader::new(&p.data)
                        .string(32767)
                        .ok()
                        .as_deref()
                        == Some("horizon")
                {
                    if let Some(control) = negotiation.require_protocol() {
                        link.reply(&negotiation_reply(control)?)?;
                    }
                    let mut w = horizon_protocol::buf::Writer::new();
                    w.string("horizon");
                    link.reply(
                        &cfg::Serverbound::CustomPayload(cfg::CustomPayload {
                            channel: "minecraft:brand".into(),
                            data: w.data,
                        })
                        .encode(),
                    )?;
                    // Only a server that identifies as Horizon hears which mods run here.
                    link.reply(
                        &cfg::Serverbound::CustomPayload(cfg::CustomPayload {
                            channel: horizon_protocol::mod_list::CHANNEL.into(),
                            data: horizon_protocol::mod_list::encode(
                                &horizon_protocol::mod_list::local(),
                            ),
                        })
                        .encode(),
                    )?;
                    if let Some(data) = horizon_client::datapack_net::offer() {
                        link.reply(
                            &cfg::Serverbound::CustomPayload(cfg::CustomPayload {
                                channel: horizon_client::datapack_net::OFFER_CHANNEL.into(),
                                data,
                            })
                            .encode(),
                        )?;
                    }
                }
                receive_brand(&p, &link.send);
            }
            cfg::Clientbound::Ping(p) => link.reply(&cfg::Serverbound::Pong(p).encode())?,
            // Know no packs: the server then sends every registry entry in full.
            cfg::Clientbound::SelectKnownPacks(_) => link.reply(
                &cfg::Serverbound::SelectKnownPacks(cfg::SelectKnownPacks { packs: vec![] })
                    .encode(),
            )?,
            cfg::Clientbound::UpdateEnabledFeatures(p) => {
                link.deliver(Event::Features(p.features)).await;
            }
            cfg::Clientbound::RegistryData(r) => registries.add(r),
            cfg::Clientbound::UpdateTags(t) => registries.add_tags(&t),
            cfg::Clientbound::CodeOfConduct(c) => {
                link.deliver(Event::CodeOfConduct(c.text)).await;
            }
            cfg::Clientbound::ResourcePackPush(p) => {
                link.deliver(Event::PackPush(p)).await;
            }
            cfg::Clientbound::ResourcePackPop(p) => {
                link.deliver(Event::PackPop(p.id)).await;
            }
            cfg::Clientbound::ShowDialog(d) => {
                link.deliver(Event::ShowDialog(d.dialog)).await;
            }
            cfg::Clientbound::ClearDialog(_) => {
                link.deliver(Event::ClearDialog).await;
            }
            cfg::Clientbound::CookieRequest(q) => {
                let payload = link.cookies.lock().unwrap().get(&q.key).cloned();
                link.reply(
                    &cfg::Serverbound::CookieResponse(cfg::CookieResponse {
                        key: q.key,
                        payload,
                    })
                    .encode(),
                )?
            }
            cfg::Clientbound::StoreCookie(p) => {
                link.cookies.lock().unwrap().insert(p.key, p.payload);
            }
            cfg::Clientbound::ServerLinks(p) => {
                link.deliver(Event::ServerLinks(p.links)).await;
            }
            cfg::Clientbound::Transfer(p) => {
                link.deliver(Event::Transfer {
                    host: p.host,
                    port: p.port,
                }).await;
                return Err(Reason::keyed("disconnect.transfer", &link.lang));
            }
            cfg::Clientbound::Disconnect(d) => return Err(Reason::tag(&d.reason, &link.lang)),
            cfg::Clientbound::FinishConfiguration(_) => {
                horizon_client::datapack_net::finish_transfer().map_err(Reason::plain)?;
                registries.custom_components = content_verified;
                link.reply(&cfg::Serverbound::FinishConfiguration(Empty).encode())?;
                link.configuring.store(false, Ordering::Relaxed);
                return Ok(registries);
            }
            _ => {}
        }
    }
}

fn negotiation_reply(control: payload_negotiation::Control) -> Result<Vec<u8>, Reason> {
    Ok(
        cfg::Serverbound::CustomPayload(cfg::CustomPayload {
            channel: payload_negotiation::CHANNEL.into(),
            data: control.encode().map_err(|e| Reason::plain(e.to_string()))?,
        })
        .encode(),
    )
}

/// The vanilla login: handshake, login start, then the server's requests
/// (compression, encryption, plugin queries) until it finishes. The inner
/// error is the server's refusal.
async fn vanilla_login(
    link: &mut Link,
    name: &str,
    host: &str,
    port: u16,
    transferred: bool,
) -> Result<Result<login::GameProfile, Reason>, Reason> {
    let e = |e: horizon_protocol::Error| Reason::plain(e.to_string());
    link.reply(
        &handshake::Serverbound::Intention(handshake::Intention {
            protocol: PROTOCOL_VERSION,
            host: host.to_owned(),
            port,
            intent: if transferred {
                handshake::TRANSFER
            } else {
                handshake::LOGIN
            },
        })
        .encode(),
    )?;
    let uuid = offline_uuid(name);
    link.reply(
        &login::Serverbound::Hello(login::ServerHello {
            name: name.to_owned(),
            uuid,
        })
        .encode(),
    )?;
    let version_of_server = link.adapter.as_ref().map(|a| a.version);
    let protocol_error = |err: String| Reason::plain(format!("Protocol error: {err}"));
    let (mut pending_compression, mut pending_keys) = (None, None::<SessionKeys>);
    Ok(Ok(loop {
        let (id, payload) = link
            .recv(Some(HANDSHAKE_WAIT_MS))
            .await
            .map_err(Reason::plain)?;
        // An older server's login: the pre-26.4 RSA key exchange, compression packet and login
        // finished, in their own layout (`net::run`; the adapter only renumbers ids).
        if let Some(version) = version_of_server {
            let mut r = Reader::new(&payload);
            match id {
                ids::login::clientbound::KEY => {
                    let hello = LegacyHello::read(version, &payload).map_err(e)?;
                    // A server that wants a Mojang account to vouch for the player.
                    if hello.should_authenticate {
                        return Ok(Err(Reason::plain(ONLINE_MODE)));
                    }
                    status(&link.send, &tr(&link.lang, "connect.encrypting"));
                    let key = RsaPublicKey::from_der(&hello.public_key)
                        .map_err(|err| protocol_error(err.to_string()))?;
                    let secret = generate_secret().map_err(e)?;
                    let mut reply = Writer::new();
                    reply.byte_array(&key.encrypt(&secret).map_err(e)?);
                    reply.byte_array(&key.encrypt(&hello.challenge).map_err(e)?);
                    link.reply(
                        &login::Serverbound::Unknown(ids::login::serverbound::KEY, reply.data).encode(),
                    )?;
                    link.c.enable_encryption(&secret);
                    continue;
                }
                ids::login::clientbound::SETUP_COMPRESSION => {
                    link.c.set_compression(r.varint().map_err(e)?);
                    continue;
                }
                ids::login::clientbound::LOGIN_FINISHED => {
                    let profile = login::GameProfile::read(&mut r).map_err(e)?;
                    link.reply(&login::Serverbound::LoginAcknowledged(Empty).encode())?;
                    break profile;
                }
                // The packets whose layouts 26.4 kept are decoded below.
                ids::login::clientbound::LOGIN_DISCONNECT
                | ids::login::clientbound::CUSTOM_QUERY
                | ids::login::clientbound::COOKIE_REQUEST => {}
                _ => continue,
            }
        }
        match login::Clientbound::decode(id, &payload).map_err(e)? {
            // Switched on with the connection options, not before.
            login::Clientbound::SetupCompression(p) => pending_compression = Some(p.threshold),
            login::Clientbound::LoginFinished(p) => {
                // The keys are installed once; a second encryption bit finds none.
                link.c
                    .apply_options(
                        p.options,
                        pending_compression,
                        pending_keys
                            .take_if(|_| p.options & OPTION_ENCRYPTION != 0)
                            .as_ref(),
                        &login::Serverbound::LoginAcknowledged(Empty).encode(),
                    )
                    .map_err(Reason::plain)?;
                break p.profile;
            }
            login::Clientbound::Disconnect(p) => {
                return Ok(Err(Reason::component(&p.reason_json, &link.lang)));
            }
            // The server's X25519 key and salt: answered with ours and the integrity digest.
            login::Clientbound::Key(hello) => {
                if hello.should_authenticate {
                    return Ok(Err(Reason::plain(ONLINE_MODE)));
                }
                let server_key = public_key_from_der(&hello.public_key)
                    .map_err(|err| protocol_error(err.to_string()))?;
                let exchange = KeyExchange::generate().map_err(e)?;
                let shared = exchange.agree(&server_key).map_err(e)?;
                let client_der = exchange.public_key_der();
                let keys = SessionKeys::derive(
                    &shared,
                    SessionInfo {
                        protocol: PROTOCOL_VERSION,
                        salt: hello.salt,
                        authentication_requested: hello.should_authenticate,
                    },
                    Peer {
                        name: &hello.server_id,
                        key_der: &hello.public_key,
                    },
                    Peer {
                        name,
                        key_der: &client_der,
                    },
                );
                status(&link.send, &tr(&link.lang, "connect.encrypting"));
                link.reply(
                    &login::Serverbound::Key(login::ClientKey {
                        client_key: client_der.to_vec(),
                        signature: keys.integrity_digest(),
                    })
                    .encode(),
                )?;
                pending_keys = Some(keys);
            }
            login::Clientbound::ApplyOptions(p) => link
                .c
                .apply_options(
                    p.options,
                    pending_compression,
                    pending_keys
                        .take_if(|_| p.options & OPTION_ENCRYPTION != 0)
                        .as_ref(),
                    &login::Serverbound::OptionsApplied(Empty).encode(),
                )
                .map_err(Reason::plain)?,
            login::Clientbound::CustomQuery(q) => link.reply(
                &login::Serverbound::CustomQueryAnswer(login::CustomQueryAnswer {
                    transaction: q.transaction,
                    payload: None,
                })
                .encode(),
            )?,
            login::Clientbound::CookieRequest(q) => {
                let payload = link.cookies.lock().unwrap().get(&q.key).cloned();
                link.reply(
                    &login::Serverbound::CookieResponse(login::CookieResponse {
                        key: q.key,
                        payload,
                    })
                    .encode(),
                )?
            }
            login::Clientbound::Unknown(..) => {}
        }
    }))
}
