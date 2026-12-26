use crate::*;

pub(crate) const ALIGNMENT_COMMAND_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

// `sync_report::classify_error` reads these messages, so the aligner's
// commands and the add-on's recognizer word a failure the same way.
pub(super) fn cli_wrote_nothing(what: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "{what} stopped without writing a result. The alignment runtime may have crashed."
    )
}

pub(super) fn cli_timed_out(what: &str) -> anyhow::Error {
    anyhow::anyhow!("{what} exceeded the two-hour command timeout.")
}

pub(super) fn cli_not_started(error: std::io::Error) -> anyhow::Error {
    anyhow::anyhow!("Failed to run alignment CLI: {error}")
}

pub(super) fn cli_failed(
    what: &str,
    status: std::process::ExitStatus,
    stderr: &[u8],
) -> anyhow::Error {
    anyhow::anyhow!(
        "{what} failed with status {status}:\n{}",
        stderr_tail(stderr)
    )
}

pub(crate) async fn read_cli_output(path: &FsPath, what: &str) -> anyhow::Result<String> {
    fs::read_to_string(path).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            cli_wrote_nothing(what)
        } else {
            error.into()
        }
    })
}

/// A command for the alignment runtime that finds the add-on's ffmpeg first
/// and does not outlive the sync that started it.
pub(super) fn alignment_command(
    cli_path: &FsPath,
    ffmpeg_path: Option<&FsPath>,
) -> anyhow::Result<Command> {
    let mut command = Command::new(cli_path);
    command.kill_on_drop(true);
    if let Some(ffmpeg_dir) = ffmpeg_path.and_then(FsPath::parent) {
        let mut paths = vec![ffmpeg_dir.to_path_buf()];
        if let Some(existing) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&existing));
        }
        command.env("PATH", std::env::join_paths(paths)?);
    }
    Ok(command)
}

pub(crate) async fn run_alignment_cli(
    cli_path: &FsPath,
    cli_args: &[String],
    ffmpeg_path: Option<&FsPath>,
    args: &[std::ffi::OsString],
    what: &str,
) -> anyhow::Result<()> {
    let mut command = alignment_command(cli_path, ffmpeg_path)?;
    command.args(cli_args).args(args).arg("--overwrite");
    finish_alignment_command(command, what).await
}

pub(super) async fn finish_alignment_command(
    mut command: Command,
    what: &str,
) -> anyhow::Result<()> {
    let output = tokio::time::timeout(ALIGNMENT_COMMAND_TIMEOUT, command.output())
        .await
        .map_err(|_| cli_timed_out(what))?
        .map_err(cli_not_started)?;
    if !output.status.success() {
        return Err(cli_failed(what, output.status, &output.stderr));
    }
    Ok(())
}

pub(super) fn stderr_tail(stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    let lines = stderr.lines().collect::<Vec<_>>();
    lines[lines.len().saturating_sub(12)..].join("\n")
}

/// What the add-on's recognizer starts each reply with; see `REPLY` in
/// `addons/readalong-sync/recognize.mjs`.
pub(super) const RECOGNIZER_REPLY: &str = "@operalibre-recognizer ";
/// How long the recognizer of a model used only for retries waits for more
/// work. Retries come in runs, and the larger model holds about 1.5 GB.
pub(super) const RETRY_RECOGNIZER_IDLE_SECONDS: u32 = 30;
/// One `recognize.mjs serve` process: a Parakeet model kept loaded, so a book
/// loads it once and not again for every window.
pub(super) struct RecognizerWorker {
    pub(super) model: &'static str,
    pub(super) child: tokio::process::Child,
    pub(super) requests: tokio::process::ChildStdin,
    pub(super) replies: tokio::io::BufReader<tokio::process::ChildStdout>,
    pub(super) stderr: PathBuf,
}

pub(super) enum RecognizerFailure {
    /// The recognizer could not recognize this audio and is still running.
    Refused(String),
    /// The process ended without answering.
    Gone(std::process::ExitStatus),
}

impl RecognizerWorker {
    pub(super) fn start(
        cli_path: &FsPath,
        recognizer: &FsPath,
        ffmpeg_path: Option<&FsPath>,
        temp_dir: &FsPath,
        model: &'static str,
        leads: bool,
    ) -> anyhow::Result<Self> {
        let stderr = temp_dir.join(format!("recognizer-{model}.log"));
        let mut command = alignment_command(cli_path, ffmpeg_path)?;
        command
            .arg(recognizer)
            .arg("serve")
            .arg(format!("--model={model}"));
        if !leads {
            command.arg(format!("--idle={RETRY_RECOGNIZER_IDLE_SECONDS}"));
        }
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::fs::File::create(&stderr)?);
        let mut child = command.spawn().map_err(cli_not_started)?;
        let requests = child.stdin.take().expect("the recognizer's input is piped");
        let replies = child
            .stdout
            .take()
            .expect("the recognizer's output is piped");
        Ok(Self {
            model,
            child,
            requests,
            replies: tokio::io::BufReader::new(replies),
            stderr,
        })
    }

    /// Has the recognizer write the timeline of `audio` to `output`. The
    /// speech runtime prints to the same stream, so other lines are skipped.
    pub(super) async fn recognize(
        &mut self,
        audio: &FsPath,
        output: &FsPath,
    ) -> Result<(), RecognizerFailure> {
        use tokio::io::AsyncBufReadExt;

        #[derive(Deserialize)]
        struct Reply {
            ok: bool,
            #[serde(default)]
            error: String,
        }
        let request = format!(
            "{}\n",
            serde_json::json!({
                "audio": audio.to_string_lossy(),
                "output": output.to_string_lossy(),
            })
        );
        let sent = self.requests.write_all(request.as_bytes()).await.is_ok()
            && self.requests.flush().await.is_ok();
        let mut line = Vec::new();
        while sent
            && matches!(self.replies.read_until(b'\n', &mut line).await, Ok(read) if read > 0)
        {
            if let Some(reply) = String::from_utf8_lossy(&line).strip_prefix(RECOGNIZER_REPLY) {
                return match serde_json::from_str::<Reply>(reply) {
                    Ok(Reply { ok: true, .. }) => Ok(()),
                    Ok(reply) => Err(RecognizerFailure::Refused(reply.error)),
                    Err(error) => Err(RecognizerFailure::Refused(error.to_string())),
                };
            }
            line.clear();
        }
        let _ = self.child.start_kill();
        match self.child.wait().await {
            Ok(status) => Err(RecognizerFailure::Gone(status)),
            Err(error) => Err(RecognizerFailure::Refused(error.to_string())),
        }
    }
}

/// The recognizers of one book, one for each model it has used. All are
/// stopped when the book's sync ends or is paused. One that gets no work for
/// a while, as a model used only for retries can, leaves by itself and is
/// started again when it is next needed.
#[derive(Default)]
pub(super) struct RecognizerWorkers(pub(super) std::sync::Mutex<Vec<RecognizerWorker>>);
impl RecognizerWorkers {
    pub(super) fn take(&self, model: &str) -> Option<RecognizerWorker> {
        let mut resting = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let at = resting.iter().position(|worker| worker.model == model)?;
        let mut worker = resting.swap_remove(at);
        matches!(worker.child.try_wait(), Ok(None)).then_some(worker)
    }

    pub(super) fn keep(&self, worker: RecognizerWorker) {
        let mut resting = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if resting.iter().all(|other| other.model != worker.model) {
            resting.push(worker);
        }
    }
}

pub(crate) async fn extract_alignment_audio(
    ffmpeg_path: &FsPath,
    source_path: &FsPath,
    output_path: &FsPath,
    start_seconds: f64,
    end_seconds: f64,
) -> anyhow::Result<()> {
    extract_alignment_audio_with_timeout(
        ffmpeg_path,
        source_path,
        output_path,
        start_seconds,
        end_seconds,
        Duration::from_secs(10 * 60),
    )
    .await
}

pub(super) async fn extract_alignment_audio_with_timeout(
    ffmpeg_path: &FsPath,
    source_path: &FsPath,
    output_path: &FsPath,
    start_seconds: f64,
    end_seconds: f64,
    timeout: Duration,
) -> anyhow::Result<()> {
    let mut command = Command::new(ffmpeg_path);
    command
        .kill_on_drop(true)
        .arg("-nostdin")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-y")
        .arg("-ss")
        .arg(format!("{start_seconds:.3}"))
        .args(FFMPEG_TRACK_INPUT_OPTIONS)
        .arg("-i")
        .arg(source_path)
        .arg("-t")
        .arg(format!("{:.3}", end_seconds - start_seconds))
        .arg("-map")
        .arg("0:a:0")
        .arg("-vn")
        .arg("-ac")
        .arg("1")
        .arg("-ar")
        .arg("16000")
        .arg("-c:a")
        .arg("pcm_s16le")
        .arg(output_path);
    let output = tokio::time::timeout(timeout, command.output())
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "FFmpeg audio extraction timed out after {:.1} seconds.",
                timeout.as_secs_f64()
            )
        })?
        .map_err(|error| anyhow::anyhow!("Failed to run ffmpeg for chapter audio: {error}"))?;
    if !output.status.success() {
        anyhow::bail!(
            "ffmpeg failed to extract chapter audio with status {}:\n{}",
            output.status,
            stderr_tail(&output.stderr)
        );
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub(crate) enum AlignmentConfig {
    Manual(PathBuf),
    Path(PathBuf),
    Managed,
}

impl AlignmentConfig {
    pub(crate) fn from_server_config(config: &ServerConfig) -> Self {
        config
            .alignment_cli_path
            .clone()
            .filter(|path| path.is_file())
            .map(Self::Manual)
            .or_else(|| find_alignment_cli_on_path().map(Self::Path))
            .unwrap_or(Self::Managed)
    }
}

pub(crate) fn find_alignment_cli_on_path() -> Option<PathBuf> {
    find_on_path(&["echogarden", "echogarden.cmd", "echogarden.exe"])
}
