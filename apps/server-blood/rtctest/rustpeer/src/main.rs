//! A second peer for testing rtc/, on webrtc-rs, set up as the Rust server's gift sender sets it up.
//! `rustpeer send FILE [ICE_SERVERS_JSON]` prints an offer, reads an answer and sends FILE as the gift sender does.
//! `rustpeer recv [ICE_SERVERS_JSON]` reads an offer, prints an answer, acknowledges every frame and prints what came.
//! Everything on standard input and output is one JSON value to a line. RELAY_ONLY=1 uses relayed candidates only.
//! STOP_AFTER=N makes the receiver vanish without a word after N bytes. INTO=FILE keeps what arrives, after what is
//! already in the file.
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt};
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::peer_connection::{
    MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler,
    RTCConfigurationBuilder, RTCIceGatheringState, RTCIceServer, RTCIceTransportPolicy, Registry,
    register_default_interceptors,
};

struct Handler {
    gathered: tokio::sync::mpsc::Sender<()>,
    channels: tokio::sync::mpsc::Sender<Arc<dyn DataChannel>>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.gathered.try_send(());
        }
    }
    async fn on_data_channel(&self, channel: Arc<dyn DataChannel>) {
        let _ = self.channels.try_send(channel);
    }
}

fn say(value: serde_json::Value) {
    use std::io::Write;
    println!("{value}");
    let _ = std::io::stdout().flush();
}

fn servers(text: Option<String>) -> anyhow::Result<Vec<RTCIceServer>> {
    let Some(text) = text else { return Ok(vec![]) };
    let list: Vec<serde_json::Value> = serde_json::from_str(&text)?;
    Ok(list
        .iter()
        .map(|s| RTCIceServer {
            urls: s["urls"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(str::to_owned)).collect(),
            username: s["username"].as_str().unwrap_or_default().into(),
            credential: s["credential"].as_str().unwrap_or_default().into(),
        })
        .collect())
}

async fn line() -> anyhow::Result<String> {
    let mut text = String::new();
    tokio::io::BufReader::new(tokio::io::stdin()).read_line(&mut text).await?;
    Ok(text)
}

async fn message(channel: &dyn DataChannel) -> anyhow::Result<(bool, bytes::BytesMut)> {
    loop {
        match channel.poll().await {
            Some(DataChannelEvent::OnMessage(m)) => return Ok((m.is_string, m.data)),
            Some(DataChannelEvent::OnClose) | None => anyhow::bail!("closed"),
            _ => {}
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn frame(offset: u64, last: bool, data: &[u8]) -> bytes::BytesMut {
    let mut f = bytes::BytesMut::with_capacity(21 + data.len());
    f.extend_from_slice(b"\x07archive");
    f.extend_from_slice(&offset.to_be_bytes());
    f.extend_from_slice(&[u8::from(last)]);
    f.extend_from_slice(&(data.len() as u32).to_be_bytes());
    f.extend_from_slice(data);
    f
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sending = args.first().is_some_and(|a| a == "send");
    let list = servers(args.get(if sending { 2 } else { 1 }).cloned())?;
    let mut media = MediaEngine::default();
    media.register_default_codecs()?;
    let registry = register_default_interceptors(Registry::new(), &mut media)?;
    let (gathered, mut complete) = tokio::sync::mpsc::channel(1);
    let (channels, mut opened) = tokio::sync::mpsc::channel(1);
    let relay = std::env::var_os("RELAY_ONLY").is_some();
    let peer = PeerConnectionBuilder::new()
        .with_configuration(
            RTCConfigurationBuilder::new()
                .with_ice_servers(list)
                .with_ice_transport_policy(if relay { RTCIceTransportPolicy::Relay } else { RTCIceTransportPolicy::All })
                .build(),
        )
        .with_media_engine(media)
        .with_interceptor_registry(registry)
        .with_runtime(webrtc::runtime::default_runtime().unwrap())
        .with_handler(Arc::new(Handler { gathered, channels }))
        .with_udp_addrs(vec!["0.0.0.0:0".to_owned()])
        .with_data_channel_send_buffer_limit(256 * 1024)
        .build()
        .await?;
    let result = if sending {
        let path = args.get(1).ok_or_else(|| anyhow::anyhow!("name a file"))?;
        let channel = peer.create_data_channel("operalibre-share", None).await?;
        peer.set_local_description(peer.create_offer(None).await?).await?;
        let _ = tokio::time::timeout(Duration::from_secs(8), complete.recv()).await;
        say(serde_json::to_value(peer.local_description().await)?);
        peer.set_remote_description(serde_json::from_str(&line().await?)?).await?;
        send(&*channel, path).await
    } else {
        peer.set_remote_description(serde_json::from_str(&line().await?)?).await?;
        peer.set_local_description(peer.create_answer(None).await?).await?;
        let _ = tokio::time::timeout(Duration::from_secs(8), complete.recv()).await;
        say(serde_json::to_value(peer.local_description().await)?);
        match tokio::time::timeout(Duration::from_secs(40), opened.recv()).await {
            Ok(Some(channel)) => receive(channel).await,
            _ => Err(anyhow::anyhow!("no channel")),
        }
    };
    if let Err(error) = &result {
        say(serde_json::json!({"error": error.to_string()}));
    }
    let _ = tokio::time::timeout(Duration::from_secs(5), peer.close()).await;
    std::process::exit(i32::from(result.is_err()));
}

/// The window, sizes and order of messages are `send_persisted_archive` and `wait_for_verified_receipt_on` in
/// apps/server/crates/sharing/src/share_sender.rs.
async fn send(channel: &dyn DataChannel, path: &str) -> anyhow::Result<()> {
    loop {
        match channel.poll().await {
            Some(DataChannelEvent::OnOpen) => break,
            Some(DataChannelEvent::OnClose) | None => anyhow::bail!("closed before it opened"),
            _ => {}
        }
    }
    let began = Instant::now();
    let mut file = tokio::fs::File::open(path).await?;
    let size = file.metadata().await?.len();
    let (mut position, mut waiting) = (0u64, std::collections::VecDeque::new());
    let mut buffer = vec![0u8; 16 * 1024];
    let mut hash = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    while position < size || !waiting.is_empty() {
        while position < size && waiting.len() < 8 {
            let wanted = (size - position).min(16 * 1024) as usize;
            file.read_exact(&mut buffer[..wanted]).await?;
            hash.update(&buffer[..wanted]);
            channel.send(frame(position, false, &buffer[..wanted])).await?;
            position += wanted as u64;
            waiting.push_back(position);
        }
        let (text, data) = message(channel).await?;
        let ack: serde_json::Value = serde_json::from_slice(&data)?;
        anyhow::ensure!(text && ack["type"] == "persisted" && ack["offset"].as_u64() == waiting.pop_front(), "bad ack");
    }
    channel.send(frame(position, true, &[])).await?;
    let sha = hex(hash.finish().as_ref());
    let (_, data) = message(channel).await?;
    let receipt: serde_json::Value = serde_json::from_slice(&data)?;
    anyhow::ensure!(receipt["type"] == "verified" && receipt["sha256"] == sha.as_str(), "bad receipt");
    channel.send_text(&serde_json::json!({"type": "receipt-confirmed", "size": size, "sha256": sha}).to_string()).await?;
    let _ = tokio::time::timeout(Duration::from_secs(30), message(channel)).await;
    say(serde_json::json!({"sent": size, "sha256": sha, "seconds": began.elapsed().as_secs_f64()}));
    Ok(())
}

async fn receive(channel: Arc<dyn DataChannel>) -> anyhow::Result<()> {
    let about = serde_json::json!({"label": channel.label().await?, "ordered": channel.ordered().await?, "protocol": channel.protocol().await?, "id": channel.id()});
    let stop: Option<u64> = std::env::var("STOP_AFTER").ok().and_then(|n| n.parse().ok());
    let mut hash = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let (mut at, mut began, mut messages) = (0u64, None, 0u64);
    let mut into = None;
    if let Some(path) = std::env::var_os("INTO") {
        let had = std::fs::read(&path).unwrap_or_default();
        hash.update(&had);
        at = had.len() as u64;
        into = Some(std::fs::OpenOptions::new().append(true).create(true).open(path)?);
    }
    let resumed = into.is_some();
    loop {
        let (text, data) = message(&*channel).await?;
        began.get_or_insert_with(Instant::now);
        messages += 1;
        anyhow::ensure!(!text && data.len() >= 21 && &data[..8] == b"\x07archive", "not a frame");
        let offset = u64::from_be_bytes(data[8..16].try_into()?);
        let size = u32::from_be_bytes(data[17..21].try_into()?) as usize;
        anyhow::ensure!(((at == 0 && !resumed) || offset == at) && size == data.len() - 21, "frame out of place");
        if data[16] == 1 {
            break;
        }
        hash.update(&data[21..]);
        at = offset + size as u64;
        if let Some(file) = &mut into {
            std::io::Write::write_all(file, &data[21..])?;
        }
        if stop.is_some_and(|n| at >= n) {
            say(serde_json::json!({"vanished": at}));
            std::process::exit(0);
        }
        channel.send_text(&format!("{{\"type\":\"persisted\",\"offset\":{at}}}")).await?;
    }
    let seconds = began.unwrap().elapsed().as_secs_f64();
    let sha = hex(hash.finish().as_ref());
    channel.send_text(&serde_json::json!({"type": "verified", "size": at, "sha256": sha}).to_string()).await?;
    let (_, data) = message(&*channel).await?;
    let confirmed: serde_json::Value = serde_json::from_slice(&data)?;
    anyhow::ensure!(confirmed["type"] == "receipt-confirmed", "not confirmed");
    say(serde_json::json!({"received": at, "sha256": sha, "seconds": seconds, "messages": messages, "channel": about}));
    Ok(())
}
