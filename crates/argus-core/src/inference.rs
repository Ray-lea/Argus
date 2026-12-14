//! What the local model servers are generating right now: tokens a second,
//! for the monitors' model reading.
//!
//! Two sources, in this order. A server that reports Prometheus counters at
//! `/metrics` (llama.cpp started with `--metrics`, vLLM, SGLang, TGI) is
//! measured live: the counters only ever grow, so the change between two
//! scrapes is the rate. Otherwise LM Studio's server log is read: its
//! `eval time` line ends every request with the average it ran at, which is
//! shown until it goes stale. Servers are found by the listening sockets of
//! processes whose executable is one of the known ones, so LM Studio's
//! per-model random port is found like a hand-started one.

use serde::{Deserialize, Serialize};

/// Tokens a second the local model servers are generating, as the monitors
/// show it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InferenceStats {
    /// Tokens a second: live while a server reports counters, the last
    /// request's average while it only logs its timings. Zero for a server
    /// that is loaded and idle.
    pub tokens_per_second: f32,
}

/// Executables that serve models locally, by their file name without the
/// extension, lower case: LM Studio's bundled runtime is `llama-server`, and
/// the rest start their own server.
#[cfg(windows)]
const SERVERS: [&str; 12] = [
    "llama-server",
    "llama_server",
    "llamacpp",
    "lmstudio",
    "lm-studio",
    "ollama",
    "ollama_llama_server",
    "koboldcpp",
    "vllm",
    "sglang",
    "text-generation-launcher",
    "ktransformers",
];

/// Counters a server's `/metrics` reports generated tokens in; the names
/// differ by server, the meaning does not.
const TOKEN_COUNTERS: [&str; 6] = [
    "llamacpp:tokens_predicted_total",
    "vllm:generation_tokens_total",
    "vllm:request_generation_tokens_sum",
    "sglang:num_generated_tokens_total",
    "tgi_request_generated_tokens_sum",
    "tgi_generation_tokens_total",
];

/// Counters of the time those tokens took, where a server keeps them: the
/// generation time measures the tokens rather than the reading, so an answer
/// shorter than a tick still shows the speed it ran at.
#[cfg(windows)]
const TOKEN_SECONDS: [&str; 1] = ["llamacpp:tokens_predicted_seconds_total"];

/// How often the probe scrapes and reads, and how often it looks for servers
/// again.
#[cfg(windows)]
const TICK: std::time::Duration = std::time::Duration::from_millis(500);
#[cfg(windows)]
const DISCOVERY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);
/// How long a timing from LM Studio's log stands after it was written:
/// longer than one request, short enough that a finished conversation stops
/// showing its speed.
#[cfg(windows)]
const LOG_FRESH: std::time::Duration = std::time::Duration::from_secs(120);
/// How much of the log's end is read to find the last `eval time` line: a
/// request's progress lines fill a few kilobytes at most.
#[cfg(windows)]
const LOG_TAIL_BYTES: u64 = 256 * 1024;
/// The least a counter must step before it is read as a rate: a slow model
/// adds a token or two per tick, and that step alone is noise.
#[cfg(windows)]
const MIN_STEP: f32 = 5.;
/// The longest a rate is averaged over while the counter steps too little:
/// two ticks of a model under ten tokens a second.
#[cfg(windows)]
const MAX_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);
/// How long a rate stands after the counter last grew: long enough to read a
/// short answer's speed, short enough that an idle model shows zero.
#[cfg(windows)]
const HOLD: std::time::Duration = std::time::Duration::from_millis(1500);

/// The sum of a Prometheus text body's token counters; none when it reports
/// none of them, which is what tells a server that keeps counters from one
/// that answers with an empty page.
pub fn tokens_in_metrics(text: &str) -> Option<f64> {
    let mut total = 0.;
    let mut found = false;
    for line in text.lines() {
        let (name, value) = match metric_line(line.trim()) {
            Some(sample) => sample,
            None => continue,
        };
        if TOKEN_COUNTERS.contains(&name) {
            total += value;
            found = true;
        }
    }
    found.then_some(total)
}

/// What a server's `/slots` reports of the tasks it runs: the tokens it has
/// generated so far and the prompt tokens it has read, summed over its slots.
/// None when the page is not a list of slots.
///
/// llama.cpp builds differ in when they write their Prometheus counters —
/// some only when a task ends, which shows nothing while it runs — but the
/// slot a task occupies counts its tokens as it generates them.
pub fn slots_in(text: &str) -> Option<(f64, f64)> {
    let slots: serde_json::Value = serde_json::from_str(text).ok()?;
    let list = slots.as_array()?;
    let (mut generated, mut processed) = (0., 0.);
    for slot in list {
        // llama.cpp lists the slot's next token in an array of one; a slot
        // that has no task yet lists none at all.
        let token = slot.get("next_token").and_then(|token| match token {
            serde_json::Value::Array(items) => items.first().cloned(),
            other => Some(other.clone()),
        });
        if let Some(count) = token
            .as_ref()
            .and_then(|token| token.get("n_decoded"))
            .and_then(serde_json::Value::as_f64)
        {
            generated += count;
        }
        if let Some(count) = slot
            .get("n_prompt_tokens_processed")
            .and_then(serde_json::Value::as_f64)
        {
            processed += count;
        }
    }
    Some((generated, processed))
}

/// The sum of the generation time those counters took, where the server keeps
/// it; none where it does not.
#[cfg(windows)]
fn seconds_in_metrics(text: &str) -> Option<f64> {
    let mut total = 0.;
    let mut found = false;
    for line in text.lines() {
        let (name, value) = match metric_line(line.trim()) {
            Some(sample) => sample,
            None => continue,
        };
        if TOKEN_SECONDS.contains(&name) {
            total += value;
            found = true;
        }
    }
    found.then_some(total)
}

/// One `name{labels} value` line of a Prometheus text body; none for a
/// comment, a blank line or anything else. Label values may hold spaces, so
/// the name ends at `{` rather than at the first space.
fn metric_line(line: &str) -> Option<(&str, f64)> {
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (name, rest) = match line.find('{') {
        Some(open) => {
            let close = open + line[open..].find('}')?;
            (line[..open].trim(), line[close + 1..].trim())
        }
        None => {
            let split = line.find(char::is_whitespace)?;
            (line[..split].trim(), line[split..].trim())
        }
    };
    // A timestamp may follow the value; the first field is the value.
    let value = rest.split_whitespace().next()?.parse().ok()?;
    Some((name, value))
}

/// The tokens a second llama.cpp ends a request's timings with, as LM Studio
/// logs them: `eval time = 51467.27 ms / 2319 tokens (22.20 ms per token,
/// 45.04 tokens per second)`. None for any other line, including the prompt
/// processing before it (`prompt eval time`), which the model does not
/// generate.
pub fn tokens_in_timing(line: &str) -> Option<f32> {
    if !line.contains("eval time =") || line.contains("prompt eval time") {
        return None;
    }
    let (_, tail) = line.rsplit_once(',')?;
    let rate = tail.split_whitespace().next()?;
    rate.parse().ok()
}

/// The last `eval time` line of a log's end and the tokens a second it
/// reports, for a log too long to read whole: `tail` is its last bytes.
pub fn last_timing(tail: &str) -> Option<f32> {
    tail.lines()
        .rev()
        .find_map(tokens_in_timing)
        .filter(|rate| rate.is_finite() && *rate >= 0.)
}

#[cfg(windows)]
mod native {
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant, SystemTime};

    use super::{
        DISCOVERY_INTERVAL, HOLD, InferenceStats, LOG_FRESH, LOG_TAIL_BYTES, MAX_WINDOW, MIN_STEP,
        SERVERS, TICK, last_timing, seconds_in_metrics, slots_in, tokens_in_metrics,
    };

    /// How long a scrape or a probe may take before the server is counted as
    /// gone: a local server answers in a millisecond or two.
    const TIMEOUT: Duration = Duration::from_millis(400);
    /// The most of a response body that is read: `/metrics` of a llama.cpp
    /// server is a few kilobytes; a huge one is not ours to read whole.
    const MAX_BODY: usize = 4 * 1024 * 1024;

    /// A server found by its listening socket, with what it has answered so
    /// far.
    struct Server {
        port: u16,
        /// It lists its tasks at `/slots`, which counts their tokens as they
        /// are generated: the live source where a server has it.
        slots: bool,
        /// It reports token counters at `/metrics`.
        counters: bool,
        /// What it is generating, as measured.
        decode: Measured,
        /// What it is reading: the prompt's tokens, while a prompt is being
        /// processed.
        prompt: Measured,
    }

    /// One counter's rate as the probe reads it: the counter and when it was
    /// read, the rate as shown, and when the counter last grew.
    #[derive(Default)]
    struct Measured {
        /// The counter and when it was read, which the next rate is measured
        /// from. It starts again after every reading and after every scrape
        /// that finds no growth, so idle time never dilutes a burst.
        window: Option<(f64, Option<f64>, Instant)>,
        /// The rate as shown.
        rate: f32,
        /// When the counter last grew: the rate stands for `HOLD` after it.
        fresh: Option<Instant>,
    }

    /// Reads what the local servers are generating, on a thread of its own:
    /// scraping every half second is no work for the sampler to carry.
    pub struct Probe {
        latest: Arc<Mutex<Option<InferenceStats>>>,
        stop: Arc<AtomicBool>,
    }

    impl Probe {
        pub fn start() -> Self {
            let latest = Arc::new(Mutex::new(None));
            let stop = Arc::new(AtomicBool::new(false));
            let (update, running) = (latest.clone(), stop.clone());
            let spawned = std::thread::Builder::new()
                .name("argus-inference".into())
                .spawn(move || {
                    crate::privilege::lower_current_thread_priority();
                    run(&update, &running);
                });
            if let Err(e) = spawned {
                crate::diagnostics::warn("inference probe", format!("{e}"));
            }
            Self { latest, stop }
        }

        /// What the servers are generating: none while none answers.
        pub fn latest(&self) -> Option<InferenceStats> {
            *self.latest.lock().ok()?
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
        }
    }

    fn run(latest: &Mutex<Option<InferenceStats>>, stop: &AtomicBool) {
        let mut servers: Vec<Server> = Vec::new();
        let mut log = LogWatch::default();
        let mut next_discovery = Instant::now();
        let mut beat: u32 = 0;
        while !stop.load(Ordering::Acquire) {
            let now = Instant::now();
            if now >= next_discovery {
                next_discovery = now + DISCOVERY_INTERVAL;
                discover(&mut servers);
                let seen = servers
                    .iter()
                    .map(|server| (server.port, server.slots, server.counters))
                    .collect::<Vec<_>>();
                log::debug!("inference probe: discovered {seen:?}");
            }
            let mut live: Option<f32> = None;
            for server in &mut servers {
                if let Some(rate) = scrape(server, now) {
                    live = Some(live.unwrap_or(0.) + rate);
                    beat += 1;
                    if beat.is_multiple_of(4) {
                        log::debug!(
                            "inference probe: port={} slots={} counters={} window={:?} rate={rate}",
                            server.port,
                            server.slots,
                            server.counters,
                            server.decode.window
                        );
                    }
                }
            }
            // Without counters, LM Studio's log tells the last request's
            // speed, as long as it is still being written: a log that has
            // stopped growing is one whose request is long over.
            let rate = live.or_else(|| log.read_timing().map(|(rate, _)| rate));
            let value = rate.map(|tokens_per_second| InferenceStats { tokens_per_second });
            if let Ok(mut slot) = latest.lock() {
                *slot = value;
            }
            std::thread::sleep(TICK);
        }
    }

    /// The listening sockets of servers started since the last look.
    fn discover(servers: &mut Vec<Server>) {
        let servings: Vec<u16> = crate::connections::list()
            .into_iter()
            .filter(|c| {
                c.protocol == "tcp"
                    && c.state == Some("listen")
                    && (c.local_address.starts_with("127.") || c.local_address == "::1")
                    && is_server(c.pid)
            })
            .map(|c| c.local_port)
            .collect();
        servers.retain(|server| servings.contains(&server.port));
        // A server restarted on its own port may have been given counters
        // since: the one that answered without them is asked again, so that
        // starting llama.cpp with `--metrics` shows without a restart of ours.
        for server in servers.iter_mut() {
            if !server.counters {
                server.counters = counters_at(server.port);
            }
            if !server.slots {
                server.slots = slots_at(server.port);
            }
        }
        for port in servings {
            if !servers.iter().any(|server| server.port == port) {
                servers.push(Server {
                    port,
                    slots: slots_at(port),
                    counters: counters_at(port),
                    decode: Measured::default(),
                    prompt: Measured::default(),
                });
            }
        }
    }

    /// Whether the process is one that serves models.
    fn is_server(pid: u32) -> bool {
        let Some(path) = crate::details::image_path_of(pid) else {
            return false;
        };
        let stem = Path::new(&path)
            .file_stem()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        SERVERS.contains(&stem.as_str())
    }

    /// Whether the server keeps token counters: a `/metrics` page that names
    /// at least one of them.
    fn counters_at(port: u16) -> bool {
        http_get(port, "/metrics").is_some_and(|body| tokens_in_metrics(&body).is_some())
    }

    /// Whether the server lists its tasks at `/slots`.
    fn slots_at(port: u16) -> bool {
        http_get(port, "/slots").is_some_and(|body| slots_in(&body).is_some())
    }

    /// The server's tokens a second, from the counter's growth since the last
    /// reading; zero while it reports none and once the last growth is older
    /// than `HOLD`.
    fn scrape(server: &mut Server, now: Instant) -> Option<f32> {
        // The tasks a server lists count their tokens as they are generated,
        // where its Prometheus counters are only written when a task ends.
        if server.slots {
            let body = http_get(server.port, "/slots")?;
            let (generated, processed) = slots_in(&body)?;
            let decoding = measure(&mut server.decode, generated, None, now);
            // A model reading a prompt generates nothing yet, though it is
            // busy: the prompt's tokens a second is what it is doing then.
            let reading = measure(&mut server.prompt, processed, None, now);
            return Some(if decoding > 0. { decoding } else { reading });
        }
        if !server.counters {
            return None;
        }
        let body = http_get(server.port, "/metrics")?;
        let total = tokens_in_metrics(&body)?;
        let took = seconds_in_metrics(&body);
        Some(measure(&mut server.decode, total, took, now))
    }

    /// A counter's rate since it was last read, as it is shown: zero while it
    /// does not grow, the rate of the growth when it does.
    fn measure(counter: &mut Measured, total: f64, took: Option<f64>, now: Instant) -> f32 {
        let Some((before, before_took, at)) = counter.window else {
            // The first read only takes the counter's baseline.
            counter.window = Some((total, took, now));
            return counter.rate;
        };
        let seconds = now.duration_since(at).as_secs_f32();
        let delta = (total - before).max(0.) as f32;
        if delta <= 0. || seconds <= 0. {
            // Nothing generated: the window starts again here, so that the
            // idle time between two requests is not averaged into either.
            counter.window = Some((total, took, now));
            if counter
                .fresh
                .is_none_or(|last| now.duration_since(last) > HOLD)
            {
                counter.rate = 0.;
                counter.fresh = None;
            }
            return counter.rate;
        }
        // A step of a token or two is the counter's resolution, not a rate: a
        // slow model is read over more ticks instead of showing their wobble.
        if delta < MIN_STEP && now.duration_since(at) < MAX_WINDOW {
            return counter.rate;
        }
        // The generation time the server counted is that of the tokens
        // themselves, where the reading's interval is mostly the tick: it is
        // the truer divisor whenever the server keeps it.
        let generated = match (before_took, took) {
            (Some(was), Some(is)) if is > was => Some((is - was) as f32),
            _ => None,
        };
        let rate = match generated {
            Some(generated) => delta / generated,
            None => delta / seconds,
        };
        // A tick that follows another that also grew is smoothed, so a steady
        // server does not flicker; a tick that follows silence takes the rate
        // as it is, so a short answer shows the speed it really ran at.
        let busy = counter
            .fresh
            .is_some_and(|last| now.duration_since(last) <= HOLD);
        counter.rate = if busy {
            counter.rate * 0.5 + rate * 0.5
        } else {
            rate
        };
        counter.window = Some((total, took, now));
        counter.fresh = Some(now);
        counter.rate
    }

    /// A GET of `path` from the server on `port`, its body; none when it
    /// does not answer, does not answer with 200, or answers with more than
    /// `MAX_BODY`.
    fn http_get(port: u16, path: &str) -> Option<String> {
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        let mut stream = TcpStream::connect_timeout(&address, TIMEOUT).ok()?;
        stream.set_read_timeout(Some(TIMEOUT)).ok()?;
        stream.set_write_timeout(Some(TIMEOUT)).ok()?;
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nUser-Agent: Argus\r\nAccept: */*\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).ok()?;
        let mut raw = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    raw.extend_from_slice(&chunk[..read]);
                    if raw.len() > MAX_BODY {
                        return None;
                    }
                }
                Err(_) => break,
            }
        }
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = String::from_utf8_lossy(&raw[..split]).to_lowercase();
        if !head.starts_with("http/1.1 200") && !head.starts_with("http/1.0 200") {
            return None;
        }
        let body = &raw[split + 4..];
        let body = if head.contains("transfer-encoding: chunked") {
            dechunk(body)?
        } else {
            body.to_vec()
        };
        Some(String::from_utf8_lossy(&body).into_owned())
    }

    /// A chunked body's payload, without its chunk sizes.
    fn dechunk(body: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut rest = body;
        loop {
            let end = rest.windows(2).position(|w| w == b"\r\n")?;
            let size = std::str::from_utf8(&rest[..end]).ok()?.trim();
            let size = usize::from_str_radix(size, 16).ok()?;
            rest = &rest[end + 2..];
            if size == 0 {
                return Some(out);
            }
            if rest.len() < size {
                return None;
            }
            out.extend_from_slice(&rest[..size]);
            rest = &rest[(size + 2).min(rest.len())..];
        }
    }

    /// LM Studio's newest server log, read from its end: the state line of
    /// its requests' timings stays in the last few kilobytes.
    #[derive(Default)]
    struct LogWatch {
        path: PathBuf,
        /// When the log last grew, and what was read then.
        read: Option<(SystemTime, Option<(f32, SystemTime)>)>,
    }

    impl LogWatch {
        /// The last request's tokens a second and when the log said so; none
        /// while LM Studio has written no request, or stopped writing a
        /// while ago.
        fn read_timing(&mut self) -> Option<(f32, SystemTime)> {
            let path = newest_log()?;
            let written = std::fs::metadata(&path).ok()?.modified().ok()?;
            // A log nobody has written to for longer than a request is one
            // whose server is idle or gone.
            if written.elapsed().ok()? > LOG_FRESH {
                return None;
            }
            if self.path != path {
                self.path = path;
                self.read = None;
            }
            if let Some((at, timing)) = self.read
                && at == written
            {
                return timing;
            }
            let timing = tail(&self.path, LOG_TAIL_BYTES)
                .and_then(|text| last_timing(&String::from_utf8_lossy(&text)))
                .map(|rate| (rate, written));
            self.read = Some((written, timing));
            timing
        }
    }

    /// The most recently written file under `~/.lmstudio/server-logs`, by
    /// its month folder.
    fn newest_log() -> Option<PathBuf> {
        let root = Path::new(&std::env::var("USERPROFILE").ok()?)
            .join(".lmstudio")
            .join("server-logs");
        let mut newest: Option<(SystemTime, PathBuf)> = None;
        for folder in std::fs::read_dir(&root).ok()?.flatten() {
            let path = folder.path();
            if !path.is_dir() {
                continue;
            }
            for file in std::fs::read_dir(&path).ok()?.flatten() {
                let path = file.path();
                if path.extension().is_none_or(|kind| kind != "log") {
                    continue;
                }
                let Ok(written) = file.metadata().and_then(|meta| meta.modified()) else {
                    continue;
                };
                if newest.as_ref().is_none_or(|(at, _)| written > *at) {
                    newest = Some((written, path));
                }
            }
        }
        newest.map(|(_, path)| path)
    }

    /// The last `bytes` of a file.
    fn tail(path: &Path, bytes: u64) -> Option<Vec<u8>> {
        let mut file = std::fs::File::open(path).ok()?;
        let length = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(bytes)))
            .ok()?;
        let mut out = Vec::new();
        file.read_to_end(&mut out).ok()?;
        Some(out)
    }

    #[cfg(test)]
    mod tests {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::{Duration, Instant};

        use super::{Measured, Server, scrape, slots_in};

        fn server(port: u16) -> Server {
            Server {
                port,
                slots: false,
                counters: true,
                decode: Measured::default(),
                prompt: Measured::default(),
            }
        }

        /// A server that answers the next `pages` requests with each in turn,
        /// as `/metrics` bodies.
        fn serve(pages: Vec<&'static str>) -> u16 {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for page in pages {
                    let Ok((mut stream, _)) = listener.accept() else {
                        return;
                    };
                    let mut request = [0u8; 1024];
                    let _ = stream.read(&mut request);
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                        page.len()
                    );
                    let _ = stream.write_all(reply.as_bytes());
                }
            });
            port
        }

        #[test]
        fn a_counter_that_grows_is_read_as_a_rate() {
            let port = serve(vec![
                "llamacpp:tokens_predicted_total 100\n",
                "llamacpp:tokens_predicted_total 400\n",
            ]);
            let mut server = server(port);
            // The first read only takes the counter's baseline.
            assert_eq!(scrape(&mut server, Instant::now()), Some(0.));
            std::thread::sleep(Duration::from_millis(200));
            let rate = scrape(&mut server, Instant::now()).unwrap();
            assert!(rate > 100., "rate {rate}");
        }

        #[test]
        fn a_short_burst_shows_its_rate_and_then_zero() {
            // 400 tokens in half a second: 800 a second, which the reading
            // must show whole rather than smoothed towards the zero before it.
            let port = serve(vec![
                "llamacpp:tokens_predicted_total 0\n",
                "llamacpp:tokens_predicted_total 400\n",
                "llamacpp:tokens_predicted_total 400\n",
                "llamacpp:tokens_predicted_total 400\n",
            ]);
            let mut server = server(port);
            let start = Instant::now();
            scrape(&mut server, start);
            let burst = scrape(&mut server, start + Duration::from_millis(500)).unwrap();
            assert!((burst - 800.).abs() < 1., "burst {burst}");
            // Held while the answer is being read, not dropped at once.
            let held = scrape(&mut server, start + Duration::from_secs(1)).unwrap();
            assert_eq!(held, 800.);
            // Gone once the growth is older than the hold.
            let idle = scrape(&mut server, start + Duration::from_secs(3)).unwrap();
            assert_eq!(idle, 0.);
        }

        #[test]
        fn a_servers_own_generation_time_is_the_truer_divisor() {
            // 200 tokens that took a quarter second of generation, read a
            // tick apart: the answer ran at 800 a second, whatever the tick's
            // own length was.
            let port = serve(vec![
                "llamacpp:tokens_predicted_total 0\nllamacpp:tokens_predicted_seconds_total 10.5\n",
                "llamacpp:tokens_predicted_total 200\nllamacpp:tokens_predicted_seconds_total 10.75\n",
            ]);
            let mut server = server(port);
            let start = Instant::now();
            scrape(&mut server, start);
            let rate = scrape(&mut server, start + Duration::from_millis(500)).unwrap();
            assert!((rate - 800.).abs() < 1., "rate {rate}");
        }

        #[test]
        fn a_slow_model_is_read_over_more_than_one_tick() {
            // Two tokens a tick is the counter's step, not a rate: 6 tokens
            // over 1.5 seconds is four a second, whatever the steps looked
            // like on their own.
            let port = serve(vec![
                "llamacpp:tokens_predicted_total 0\n",
                "llamacpp:tokens_predicted_total 2\n",
                "llamacpp:tokens_predicted_total 4\n",
                "llamacpp:tokens_predicted_total 6\n",
            ]);
            let mut server = server(port);
            let start = Instant::now();
            scrape(&mut server, start);
            let mut rate = 0.;
            for tick in 1..=3 {
                rate = scrape(&mut server, start + Duration::from_millis(500 * tick)).unwrap();
            }
            assert!((rate - 4.).abs() < 0.5, "rate {rate}");
        }

        #[test]
        fn a_servers_slots_count_the_tokens_they_generate() {
            let serving = r#"[{"id":0,"n_prompt_tokens":80,"n_prompt_tokens_processed":80,
                "is_processing":true,"next_token":[{"has_next_token":true,"n_decoded":100}]}]"#;
            assert_eq!(slots_in(serving), Some((100., 80.)));
            // A slot that has no task yet counts nothing.
            assert_eq!(
                slots_in(r#"[{"id":0,"n_prompt_tokens_processed":0}]"#),
                Some((0., 0.))
            );
            // A page that is not a list of slots is not a source at all.
            assert_eq!(slots_in(r#"{"error":"slots are disabled"}"#), None);
        }

        #[test]
        fn the_slots_count_tokens_where_the_counters_stand_still() {
            // A llama.cpp build that only writes its counters when a task
            // ends: every tick of a running task reports the same total, while
            // the slot it occupies counts the tokens as they are generated.
            let port = serve(vec![
                r#"[{"is_processing":true,"n_prompt_tokens_processed":0,"next_token":[{"n_decoded":0}]}]"#,
                r#"[{"is_processing":true,"n_prompt_tokens_processed":0,"next_token":[{"n_decoded":20}]}]"#,
            ]);
            let mut server = server(port);
            server.slots = true;
            let start = Instant::now();
            scrape(&mut server, start);
            let rate = scrape(&mut server, start + Duration::from_millis(500)).unwrap();
            assert!((rate - 40.).abs() < 1., "rate {rate}");
        }

        #[test]
        fn a_prompt_being_read_shows_its_own_rate() {
            // Nothing generated yet, the prompt's own progress is the reading.
            let port = serve(vec![
                r#"[{"is_processing":true,"n_prompt_tokens_processed":0,"next_token":[{"n_decoded":0}]}]"#,
                r#"[{"is_processing":true,"n_prompt_tokens_processed":600,"next_token":[{"n_decoded":0}]}]"#,
            ]);
            let mut server = server(port);
            server.slots = true;
            let start = Instant::now();
            scrape(&mut server, start);
            let rate = scrape(&mut server, start + Duration::from_millis(500)).unwrap();
            assert!((rate - 1200.).abs() < 1., "rate {rate}");
        }
    }
}

/// What the local servers are generating, read on a thread of its own;
/// nothing at all where nothing can be read.
pub struct InferenceProbe {
    #[cfg(windows)]
    native: native::Probe,
}

impl InferenceProbe {
    /// Starts reading, in the background.
    pub fn start() -> Self {
        Self {
            #[cfg(windows)]
            native: native::Probe::start(),
        }
    }

    /// What the servers are generating: none while none answers.
    pub fn latest(&self) -> Option<InferenceStats> {
        #[cfg(windows)]
        {
            return self.native.latest();
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

impl Default for InferenceProbe {
    fn default() -> Self {
        Self::start()
    }
}

#[cfg(test)]
mod tests {
    use super::{last_timing, tokens_in_metrics, tokens_in_timing};

    #[test]
    fn counters_add_up_by_their_server_s_names() {
        let body = "\
# HELP llamacpp:tokens_predicted_total Number of prompt tokens processed.
# TYPE llamacpp:tokens_predicted_total counter
llamacpp:tokens_predicted_total 1234
llamacpp:tokens_predicted_seconds_total 56.7
";
        assert_eq!(tokens_in_metrics(body), Some(1234.));
        let labelled = "vllm:generation_tokens_total{model=\"Qwen 3 32B\",engine=\"0\"} 42.0\n";
        assert_eq!(tokens_in_metrics(labelled), Some(42.));
        assert_eq!(tokens_in_metrics("# nothing here\n"), None);
        assert_eq!(tokens_in_metrics("llamacpp:slots_active 1\n"), None);
    }

    #[test]
    fn a_request_s_timing_names_the_tokens_a_second_it_generated_at() {
        let generated = "16.41.154.192 I slot print_timing: id  0 | task 12841 |        eval time =   51467.27 ms /  2319 tokens (   22.20 ms per token,    45.04 tokens per second)";
        assert_eq!(tokens_in_timing(generated), Some(45.04));
        let prompt = "4.36.784.264 I slot print_timing: id  0 | task 0 | prompt eval time =    9546.30 ms / 19920 tokens (    0.48 ms per token,  2086.67 tokens per second)";
        assert_eq!(tokens_in_timing(prompt), None);
        let progress = "4.36.784.264 I slot print_timing: id  0 | task 0 | prompt processing, n_tokens =   8192, progress = 0.32, t =   3.16 s / 2590.77 tokens per second";
        assert_eq!(tokens_in_timing(progress), None);
    }

    #[test]
    fn the_last_timing_of_a_log_s_end_is_the_one_shown() {
        let log = "\
prompt eval time =    1023.37 ms /   615 tokens (    1.66 ms per token,   600.96 tokens per second)\n\
17.30.389.181 I slot print_timing: id  0 | task 15173 |        eval time =   46097.09 ms /  1965 tokens (   23.47 ms per token,    42.61 tokens per second)\n\
18.11.446.124 I slot print_timing: id  0 | task 17142 |        eval time =   38414.04 ms /  1667 tokens (   23.06 ms per token,    43.37 tokens per second)\n";
        assert_eq!(last_timing(log), Some(43.37));
        assert_eq!(last_timing("no timing yet\n"), None);
    }
}
