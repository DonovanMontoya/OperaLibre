#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[path = "../../shared/update_backups.rs"]
mod update_backups;

use std::{
    env,
    fs::{self, OpenOptions},
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
use std::os::unix::{fs::OpenOptionsExt, process::CommandExt};
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

const STARTUP_CEILING: Duration = Duration::from_secs(10 * 60);
const SHUTDOWN_CEILING: Duration = Duration::from_secs(30);
/// How often a starting server is asked whether it is ready.
const READINESS_POLL: Duration = Duration::from_millis(50);
/// How often a stopping process is looked for. Linux reads one small file for
/// that; the other systems start a program each time.
const PROCESS_POLL: Duration =
    Duration::from_millis(if cfg!(target_os = "linux") { 25 } else { 250 });

#[derive(Debug, PartialEq, Eq)]
enum StartOutcome {
    Ready,
    StillStarting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerReadiness {
    Absent,
    Starting,
    Ready,
    Unavailable,
    Unverified,
}

fn main() {
    if let Err(error) = run() {
        let arguments: Vec<_> = env::args_os().collect();
        let updating = arguments.get(1).is_some_and(|arg| arg == "--apply-update");
        let root = if updating {
            named_update_argument(&arguments, "--install-root").map(PathBuf::from)
        } else {
            installation_root()
        }
        .unwrap_or_else(|_| PathBuf::from("."));
        let message = format!("OperaLibre could not complete the requested action:\n\n{error}");
        eprintln!("{message}");
        append_log(&root, &message);
        let _ = fs::write(root.join("LAUNCH-ERROR.txt"), format!("{message}\n"));
        if !updating && !arguments.iter().any(|arg| arg == "--service-start") {
            show_message(&message);
        }
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let arguments: Vec<_> = env::args_os().collect();
    if arguments
        .get(1)
        .is_some_and(|argument| argument == "--apply-update")
    {
        return apply_update(&arguments);
    }

    let root = installation_root()?;
    env::set_current_dir(&root)
        .map_err(|error| format!("Could not open {}: {error}", root.display()))?;

    if arguments.get(1).is_some_and(|arg| arg == "--service-start") {
        return start_supervised_server(&root);
    }

    if is_stop_launcher() {
        return stop_server(&root);
    }

    if start_server(&root, true, None)? == StartOutcome::StillStarting {
        let port = configured_port(&root.join("server.config")).unwrap_or(4920);
        return Err(format!(
            "OperaLibre is still starting. Scanning a large library can take a while. Run the launcher again to check port {port}, or check {} for details.",
            server_log_path(&root).display()
        ));
    }
    Ok(())
}

fn data_dir(root: &Path) -> PathBuf {
    configured_value(&root.join("server.config"), "data_dir")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("OPERALIBRE_DATA_DIR").map(PathBuf::from))
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                root.join(path)
            }
        })
        .unwrap_or_else(|| root.join("data"))
}

fn server_log_path(root: &Path) -> PathBuf {
    data_dir(root).join("server.log")
}

fn pid_path(root: &Path) -> PathBuf {
    data_dir(root).join("operalibre-server.pid")
}

fn append_log(root: &Path, message: &str) {
    if let Ok(mut log) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(server_log_path(root))
    {
        let _ = writeln!(log, "[launcher] {message}");
    }
}

fn installation_root() -> Result<PathBuf, String> {
    let executable =
        env::current_exe().map_err(|error| format!("Could not locate the launcher: {error}"))?;
    let parent = executable
        .parent()
        .ok_or_else(|| "The launcher has no parent folder.".to_string())?;

    if cfg!(target_os = "macos") && parent.file_name().is_some_and(|name| name == "MacOS") {
        return parent
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .ok_or_else(|| "The macOS app is not inside an OperaLibre package.".to_string());
    }

    Ok(parent.to_path_buf())
}

fn is_stop_launcher() -> bool {
    env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|path| path.contains("stop operalibre") || path.contains("stop-operalibre"))
        || env::args().any(|argument| argument == "--stop")
}

fn start_server(
    root: &Path,
    open_when_ready: bool,
    trial_token: Option<&str>,
) -> Result<StartOutcome, String> {
    fs::create_dir_all(root.join("audiobooks"))
        .map_err(|error| format!("Could not create the audiobooks folder: {error}"))?;
    let data_dir = data_dir(root);
    fs::create_dir_all(&data_dir)
        .map_err(|error| format!("Could not create the data folder: {error}"))?;
    secure_directory(&data_dir)?;

    let port = server_port(root);
    let log_path = data_dir.join("server.log");

    let server_name = server_binary_name();
    let server_path = root.join(server_name);
    if !server_path.is_file() {
        return Err(format!(
            "{server_name} is missing. Extract the complete combined package before starting."
        ));
    }

    // Already-running processes must always authenticate.
    if let Some(outcome) = wait_for_readiness(root, port, open_when_ready, &log_path, None)? {
        return Ok(outcome);
    }

    let mut log_options = OpenOptions::new();
    log_options.create(true).append(true);
    #[cfg(unix)]
    log_options.mode(0o600);
    let stdout = log_options
        .open(&log_path)
        .map_err(|error| format!("Could not open {}: {error}", log_path.display()))?;
    let stderr = stdout
        .try_clone()
        .map_err(|error| format!("Could not prepare the server log: {error}"))?;

    let mut command = Command::new(&server_path);
    command
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    match trial_token {
        Some(token) => command.env(UPDATE_TRIAL_ENV, token),
        None => command.env_remove(UPDATE_TRIAL_ENV),
    };

    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);

    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not launch {}: {error}", server_path.display()))?;
    // Normal startup leaves publication to the server that bound the port.
    // During a managed update we need to retire even a failed trial child.
    if !open_when_ready {
        let pid_path = pid_path(root);
        fs::write(&pid_path, child.id().to_string())
            .map_err(|error| format!("Could not save the server process ID: {error}"))?;
        secure_file(&pid_path)?;
    }

    let outcome = wait_for_readiness(
        root,
        port,
        open_when_ready,
        &log_path,
        Some((&mut child, trial_token.is_some())),
    )?
    .expect("a started server is polled until it settles, never given up on");
    if outcome == StartOutcome::StillStarting {
        append_log(
            root,
            "the server is still starting after the launcher's wait; leaving it running",
        );
    }
    Ok(outcome)
}

fn wait_for_readiness(
    root: &Path,
    port: u16,
    open_when_ready: bool,
    log_path: &Path,
    child: Option<(&mut Child, bool)>,
) -> Result<Option<StartOutcome>, String> {
    let deadline = Instant::now() + STARTUP_CEILING;
    let format = match (&child, open_when_ready) {
        (Some((_, true)), false) => HealthFormat::ManagedTrial,
        (Some((_, false)), false) => HealthFormat::ManagedRecovery,
        _ => HealthFormat::Authenticated,
    };
    let mut child = child.map(|(process, _)| process);
    loop {
        let child_pid = child.as_deref().map(Child::id);
        match server_readiness(root, port, format, child_pid) {
            ServerReadiness::Unverified => {
                return Err(format!(
                    "Could not verify this installation's server on port {port}. Check that the launcher and server came from the same release and that the port is free."
                ));
            }
            ServerReadiness::Ready => {
                if open_when_ready {
                    open_browser(port)?;
                }
                return Ok(Some(StartOutcome::Ready));
            }
            ServerReadiness::Unavailable => {
                return Err(format!(
                    "The server is running, but its library could not be loaded. Open {} for details.",
                    log_path.display()
                ));
            }
            ServerReadiness::Absent if child.is_none() => return Ok(None),
            ServerReadiness::Absent | ServerReadiness::Starting => {}
        }
        if let Some(child) = &mut child {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return Err(format!(
                        "The server exited during startup ({status}). Open {} for details.",
                        log_path.display()
                    ));
                }
                Ok(None) => {}
                Err(error) => {
                    return Err(format!("Could not check on the server process: {error}"));
                }
            }
        }
        if Instant::now() >= deadline {
            return Ok(Some(StartOutcome::StillStarting));
        }
        thread::sleep(READINESS_POLL);
    }
}

#[cfg(unix)]
fn secure_directory(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("Could not secure {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn secure_directory(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn secure_file(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("Could not secure {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn secure_file(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn update_lock(root: &Path) -> Result<fs::File, String> {
    let data = data_dir(root);
    fs::create_dir_all(&data).map_err(|error| error.to_string())?;
    secure_directory(&data)?;
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    options.mode(0o600);
    let file = options
        .open(data.join("update.lock"))
        .map_err(|error| error.to_string())?;
    file.lock()
        .map_err(|error| format!("Could not lock the update handoff: {error}"))?;
    Ok(file)
}

#[cfg(target_os = "linux")]
fn start_supervised_server(root: &Path) -> Result<(), String> {
    let _lock = update_lock(root)?;
    stop_server(root)?;
    fs::write(pid_path(root), std::process::id().to_string())
        .map_err(|error| format!("Could not save the supervised PID: {error}"))?;
    secure_file(&pid_path(root))?;
    let error = Command::new(root.join(server_binary_name()))
        .current_dir(root)
        .exec();
    Err(format!("Could not start the supervised server: {error}"))
}

#[cfg(not(target_os = "linux"))]
fn start_supervised_server(_root: &Path) -> Result<(), String> {
    Err("--service-start is supported only on Linux.".to_string())
}

fn publish_update_result(root: &Path, result: &Result<(), String>) -> Result<(), String> {
    let message = match result {
        Ok(()) => format!(
            "Succeeded: {}",
            fs::read_to_string(root.join("VERSION.txt"))
                .unwrap_or_default()
                .trim()
        ),
        Err(error) => format!("Failed: {error}"),
    };
    append_log(root, &message);
    eprintln!("{message}");
    let data = data_dir(root);
    let temporary = data.join("update-result.txt.tmp");
    fs::write(&temporary, format!("{message}\n")).map_err(|error| error.to_string())?;
    secure_file(&temporary)?;
    fs::rename(temporary, data.join("update-result.txt")).map_err(|error| error.to_string())
}

fn apply_update(arguments: &[std::ffi::OsString]) -> Result<(), String> {
    let root = PathBuf::from(named_update_argument(arguments, "--install-root")?);
    let _lock = update_lock(&root)?;
    let result = apply_update_inner(arguments);
    let published = publish_update_result(&root, &result);
    match (result, published) {
        (Err(error), _) => Err(error),
        (Ok(()), Err(error)) => Err(format!(
            "Update installed, but could not publish its result: {error}"
        )),
        (Ok(()), Ok(())) => Ok(()),
    }
}

fn apply_update_inner(arguments: &[std::ffi::OsString]) -> Result<(), String> {
    let package_root = required_update_argument(arguments, 2, "update package")?;
    let install_root = named_update_argument(arguments, "--install-root")?;
    let server_pid = named_update_argument(arguments, "--server-pid")?
        .to_string_lossy()
        .parse::<u32>()
        .map_err(|_| "The update server process ID is invalid.".to_string())?;
    let port = named_update_argument(arguments, "--port")?
        .to_string_lossy()
        .parse::<u16>()
        .map_err(|_| "The update server port is invalid.".to_string())?;
    let includes_web = match optional_named_update_argument(arguments, "--layout") {
        None => true,
        Some(layout) if layout == "combined" => true,
        Some(layout) if layout == "server-only" => false,
        Some(layout) => {
            return Err(format!(
                "The update layout {} is not supported.",
                layout.to_string_lossy()
            ));
        }
    };

    let package_root = PathBuf::from(package_root);
    let install_root = PathBuf::from(install_root);
    validate_update_paths(&package_root, &install_root)?;
    let trial_token = update_trial_token()?;
    wait_for_server_exit(server_pid, port)?;

    let backups = data_dir(&install_root).join("update-backups");
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("Could not create an update timestamp: {error}"))?
        .as_secs();
    let server_name = server_binary_name();
    let install_server = install_root.join(server_name);
    let install_web = install_root.join("web");
    let install_version = install_root.join("VERSION.txt");
    let preparation = create_backup_generation(&backups, timestamp)
        .map_err(|error| {
            format!(
                "Could not create an update backup in {}: {error}",
                backups.display()
            )
        })
        .and_then(|backup_root| {
            let result = prepare_update(&install_root, &backup_root, includes_web);
            if result.is_err() {
                let _ = fs::remove_dir_all(backup_root.join("data"));
            }
            result.map(|()| backup_root)
        });
    let backup_root = match preparation {
        Ok(backup_root) => backup_root,
        Err(staging_error) => {
            let restart = start_server(&install_root, false, None).and_then(require_ready_start);
            return Err(match restart {
                Ok(()) => format!(
                    "Could not prepare the update; the previous server was restarted: {staging_error}"
                ),
                Err(restart_error) => format!(
                    "Could not prepare the update ({staging_error}), and could not restart the previous server ({restart_error}). Check {}.",
                    backups.display()
                ),
            });
        }
    };
    let data_snapshot = backup_root.join("data");

    let mut commit_refused = false;
    let install_result = (|| -> Result<(), String> {
        move_required(&package_root.join(server_name), &install_server)?;
        if includes_web {
            move_required(&package_root.join("web"), &install_web)?;
        }
        refresh_launchers(&package_root, &install_root)?;
        move_required(&package_root.join("VERSION.txt"), &install_version)?;
        set_executable(&install_server)?;
        require_ready_start(start_server(&install_root, false, Some(&trial_token))?)?;
        let commit = commit_update_trial(server_port(&install_root), &trial_token);
        commit_refused = matches!(commit, Err(CommitFailure::Refused(_)));
        match commit.map_err(CommitFailure::into_message)? {
            TrialCommit::Committed => {}
            TrialCommit::Unsupported => append_log(
                &install_root,
                "this build predates update trials; changes made while it was starting are not protected by a rollback",
            ),
        }
        Ok(())
    })();

    if let Err(update_error) = install_result {
        // Decide only once the trial has stopped: a commit it records after
        // this check could open routes that a restore would then overwrite.
        let stopped = stop_server(&install_root);
        let record = read_commit_record(&install_root, &trial_token);
        match after_failed_update(stopped, record, commit_refused) {
            AfterFailure::RollBack => {
                return match rollback_update(&install_root, &backup_root, includes_web, true) {
                    Ok(()) => Err(format!(
                        "The update failed and OperaLibre restored the previous version: {update_error}"
                    )),
                    Err(rollback_error) => Err(format!(
                        "The update failed ({update_error}) and rollback also failed ({rollback_error}). The previous files remain in {}.",
                        backup_root.display()
                    )),
                };
            }
            AfterFailure::KeepCommitted => {
                append_log(
                    &install_root,
                    &format!(
                        "the new build committed the update but its answer was lost ({update_error}); keeping its data and starting it again"
                    ),
                );
                start_server(&install_root, false, None)
                    .and_then(require_ready_start)
                    .map_err(|restart_error| {
                        format!(
                            "The update was committed, but the new server could not be started again ({restart_error}). Data was left as the new build saved it; the copy taken before the update is in {}.",
                            data_snapshot.display()
                        )
                    })?;
            }
            AfterFailure::LeaveRunning(stop_error) => {
                return Err(format!(
                    "The update failed ({update_error}), and the new server could not be stopped ({stop_error}), so nothing was rolled back. Data was left as it is; the copy taken before the update is in {}.",
                    backup_root.display()
                ));
            }
            AfterFailure::Uncertain(reason) => {
                append_log(
                    &install_root,
                    &format!(
                        "could not tell whether the new build accepted changes ({reason}); keeping its data and the copy taken before the update"
                    ),
                );
                return match rollback_update(&install_root, &backup_root, includes_web, false) {
                    Ok(()) => Err(format!(
                        "The update failed ({update_error}). OperaLibre could not tell whether the new build had accepted changes ({reason}), so it restored the previous version without touching the data. The copy taken before the update is in {}.",
                        backup_root.display()
                    )),
                    Err(rollback_error) => Err(format!(
                        "The update failed ({update_error}). OperaLibre could not tell whether the new build had accepted changes ({reason}), so nothing was restored ({rollback_error}). The new build and its data were left in place; the copy taken before the update is in {}.",
                        backup_root.display()
                    )),
                };
            }
        }
    }

    let _ = fs::remove_file(trial_commit_record(&install_root));
    let _ = fs::remove_dir_all(&data_snapshot);
    let _ = fs::remove_file(backup_root.join(RESTORE_PENDING));
    let _ = fs::remove_dir(backup_root.join(FAILED_DATA_PARTIAL));
    if let Err(error) = update_backups::complete_and_prune(&backup_root) {
        append_log(
            &install_root,
            &format!("could not finish pruning update backups: {error}"),
        );
    }
    Ok(())
}

fn create_backup_generation(backups: &Path, mut timestamp: u64) -> std::io::Result<PathBuf> {
    fs::create_dir_all(backups)?;
    loop {
        let backup = backups.join(timestamp.to_string());
        match update_backups::create_generation(&backup) {
            Ok(()) => return Ok(backup),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => timestamp += 1,
            Err(error) => return Err(error),
        }
    }
}

fn required_update_argument(
    arguments: &[std::ffi::OsString],
    index: usize,
    label: &str,
) -> Result<std::ffi::OsString, String> {
    arguments
        .get(index)
        .cloned()
        .ok_or_else(|| format!("The {label} argument is missing."))
}

fn named_update_argument(
    arguments: &[std::ffi::OsString],
    name: &str,
) -> Result<std::ffi::OsString, String> {
    optional_named_update_argument(arguments, name)
        .ok_or_else(|| format!("The {name} update argument is missing."))
}

fn optional_named_update_argument(
    arguments: &[std::ffi::OsString],
    name: &str,
) -> Option<std::ffi::OsString> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn validate_update_paths(package_root: &Path, install_root: &Path) -> Result<(), String> {
    if !package_root.is_dir() || !install_root.is_dir() {
        return Err("The update package or OperaLibre installation folder is missing.".to_string());
    }
    if !package_root.join(server_binary_name()).is_file()
        || !package_root.join("web").is_dir()
        || !package_root.join("VERSION.txt").is_file()
    {
        return Err("The staged update package is incomplete.".to_string());
    }
    if !data_dir(install_root).is_dir() || !install_root.join("server.config").is_file() {
        return Err("The target is not a managed OperaLibre installation.".to_string());
    }
    Ok(())
}

fn wait_for_server_exit(server_pid: u32, port: u16) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(45);
    while Instant::now() < deadline {
        if !process_is_running(server_pid) && connect_to_server(port).is_err() {
            return Ok(());
        }
        thread::sleep(PROCESS_POLL);
    }
    Err(format!(
        "Server process {server_pid} did not stop before the update timeout."
    ))
}

#[cfg(target_os = "linux")]
fn process_is_running(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let state = stat
        .rsplit_once(')')
        .map(|(_, rest)| rest.trim_start())
        .and_then(|rest| rest.chars().next());
    !matches!(state, None | Some('Z') | Some('X'))
}

#[cfg(all(unix, not(target_os = "linux")))]
fn process_is_running(pid: u32) -> bool {
    Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .is_some_and(|output| {
            let state = String::from_utf8_lossy(&output.stdout);
            let state = state.trim();
            !state.is_empty() && !state.starts_with('Z')
        })
}

#[cfg(windows)]
fn process_is_running(pid: u32) -> bool {
    Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains(&pid.to_string()))
}

fn process_command_matches(command: &str, expected_executable: &Path) -> bool {
    let expected = expected_executable.to_string_lossy();
    let command = command.trim();
    command == expected
        || command
            .strip_prefix(expected.as_ref())
            .is_some_and(|remainder| remainder.chars().next().is_some_and(char::is_whitespace))
}

#[cfg(unix)]
fn process_is_operalibre_server(pid: u32, root: &Path) -> bool {
    let expected = fs::canonicalize(root.join(server_binary_name()))
        .unwrap_or_else(|_| root.join(server_binary_name()));
    #[cfg(target_os = "linux")]
    if let Ok(actual) = fs::read_link(format!("/proc/{pid}/exe")) {
        return fs::canonicalize(&actual).unwrap_or(actual) == expected;
    }

    Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "command="])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .is_some_and(|output| {
            process_command_matches(&String::from_utf8_lossy(&output.stdout), &expected)
        })
}

#[cfg(windows)]
fn process_is_operalibre_server(pid: u32, root: &Path) -> bool {
    let expected = fs::canonicalize(root.join(server_binary_name()))
        .unwrap_or_else(|_| root.join(server_binary_name()));
    // The console's own code page would garble a folder name with an accent.
    let script = format!(
        "[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false; \
         (Get-CimInstance Win32_Process -Filter 'ProcessId = {pid}').ExecutablePath"
    );
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .is_some_and(|actual| {
            // `canonicalize` puts `\\?\` before a path and Windows does not, so
            // the two match only once both have been through it.
            let actual = PathBuf::from(actual.trim());
            fs::canonicalize(&actual)
                .unwrap_or(actual)
                .as_os_str()
                .eq_ignore_ascii_case(&expected)
        })
}

fn server_binary_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "operalibre-server.exe"
    } else {
        "operalibre-server"
    }
}

fn move_if_exists(source: &Path, destination: &Path) -> Result<(), String> {
    if !source.exists() {
        return Ok(());
    }
    fs::rename(source, destination).map_err(|error| {
        format!(
            "Could not move {} to {}: {error}",
            source.display(),
            destination.display()
        )
    })
}

fn move_required(source: &Path, destination: &Path) -> Result<(), String> {
    if !source.exists() {
        return Err(format!("The update is missing {}.", source.display()));
    }
    move_if_exists(source, destination)
}

fn stage_installed_files(
    install_root: &Path,
    backup_root: &Path,
    includes_web: bool,
) -> Result<(), String> {
    fs::create_dir_all(backup_root)
        .map_err(|error| format!("Could not create {}: {error}", backup_root.display()))?;
    if !install_root.join("VERSION.txt").exists() {
        fs::write(backup_root.join(NO_VERSION_MARKER), b"")
            .map_err(|error| format!("Could not record the missing VERSION.txt: {error}"))?;
    }
    let mut moved = Vec::new();
    for name in [server_binary_name(), "web", "VERSION.txt"] {
        if name == "web" && !includes_web {
            continue;
        }
        let source = install_root.join(name);
        if !source.exists() {
            continue;
        }
        if let Err(error) = move_required(&source, &backup_root.join(name)) {
            let mut restore_errors = Vec::new();
            for moved_name in moved.into_iter().rev() {
                if let Err(restore_error) = move_required(
                    &backup_root.join(moved_name),
                    &install_root.join(moved_name),
                ) {
                    restore_errors.push(restore_error);
                }
            }
            return if restore_errors.is_empty() {
                Err(error)
            } else {
                Err(format!(
                    "{error}; restoring staged files also failed: {}. Backups remain in {}.",
                    restore_errors.join("; "),
                    backup_root.display()
                ))
            };
        }
        moved.push(name);
    }
    Ok(())
}

fn prepare_update(
    install_root: &Path,
    backup_root: &Path,
    includes_web: bool,
) -> Result<(), String> {
    // A record left by an earlier update would make this one's outcome
    // unknowable, so it must be gone before the trial can write its own.
    remove_if_exists(&trial_commit_record(install_root))
        .and_then(|()| snapshot_data(&data_dir(install_root), &backup_root.join("data")))
        .and_then(|()| prepare_rollback_records(backup_root))
        .and_then(|()| save_launchers(install_root, backup_root))
        .and_then(|()| stage_installed_files(install_root, backup_root, includes_web))
}

const RESTORE_REQUIRED: &str = "restore-required";
const RESTORE_PENDING: &str = "restore-pending";
const FAILED_DATA: &str = "failed-data";
const FAILED_DATA_PARTIAL: &str = "failed-data.partial";

fn prepare_rollback_records(backup_root: &Path) -> Result<(), String> {
    let partial = backup_root.join(FAILED_DATA_PARTIAL);
    fs::create_dir_all(&partial)
        .map_err(|error| format!("Could not create {}: {error}", partial.display()))?;
    let pending = backup_root.join(RESTORE_PENDING);
    fs::write(&pending, b"")
        .map_err(|error| format!("Could not create {}: {error}", pending.display()))?;
    sync_file(&pending)?;
    sync_directory(backup_root);
    Ok(())
}

fn roll_back_data(install_root: &Path, data: &Path, backup_root: &Path) -> Result<(), String> {
    let marker = backup_root.join(RESTORE_REQUIRED);
    let kept = if marker.is_file() {
        "left the failed build's data as an earlier rollback kept it".to_string()
    } else {
        let kept = match preserve_failed_data(data, backup_root) {
            Ok(kept) => format!("kept the failed build's data in {}", kept.display()),
            Err(error) => format!("could not keep the failed build's data: {error}"),
        };
        if let Err(error) = fs::rename(backup_root.join(RESTORE_PENDING), &marker)
            .or_else(|_| fs::write(&marker, b""))
        {
            append_log(
                install_root,
                &format!("could not record the data restore ({error}); restoring anyway"),
            );
        }
        sync_directory(backup_root);
        kept
    };
    restore_data(data, &backup_root.join("data"))?;
    append_log(
        install_root,
        &format!(
            "the failed update had upgraded the data; restored the copy taken before it and {kept}"
        ),
    );
    Ok(())
}

/// Rolls back a stopped failed build. Without `may_restore`, data the
/// previous build cannot read stops the rollback before anything changes,
/// and the snapshot is kept.
fn rollback_update(
    install_root: &Path,
    backup_root: &Path,
    includes_web: bool,
    may_restore: bool,
) -> Result<(), String> {
    let server_name = server_binary_name();
    let data = data_dir(install_root);
    let snapshot = backup_root.join("data");
    let restore_marker = backup_root.join(RESTORE_REQUIRED);
    if restore_marker.is_file() || data_was_upgraded(&data, &snapshot) {
        if !may_restore {
            return Err("the previous version cannot read the new build's data".to_string());
        }
        roll_back_data(install_root, &data, backup_root)?;
    }
    let backup_version = backup_root.join("VERSION.txt");
    if backup_version.exists() {
        restore_backed_up(&backup_version, &install_root.join("VERSION.txt"))?;
    } else if backup_root.join(NO_VERSION_MARKER).exists() {
        remove_if_exists(&install_root.join("VERSION.txt"))?;
    }
    restore_backed_up(
        &backup_root.join(server_name),
        &install_root.join(server_name),
    )?;
    if includes_web {
        restore_backed_up(&backup_root.join("web"), &install_root.join("web"))?;
    }
    restore_launchers(install_root, backup_root)?;
    set_executable(&install_root.join(server_name))?;
    require_ready_start(start_server(install_root, false, None)?)?;
    if !may_restore {
        return Ok(());
    }
    let _ = fs::remove_dir_all(snapshot);
    let _ = fs::remove_file(restore_marker);
    let _ = fs::remove_file(backup_root.join(RESTORE_PENDING));
    let _ = fs::remove_dir(backup_root.join(FAILED_DATA_PARTIAL));
    Ok(())
}

const NO_VERSION_MARKER: &str = "no-version";

fn restore_backed_up(backup: &Path, installed: &Path) -> Result<(), String> {
    if !backup.exists() {
        return if installed.exists() {
            Ok(())
        } else {
            Err(format!("The update is missing {}.", backup.display()))
        };
    }
    remove_if_exists(installed)?;
    move_required(backup, installed)
}

fn preserve_failed_data(data: &Path, backup_root: &Path) -> Result<PathBuf, String> {
    let kept = backup_root.join(FAILED_DATA);
    if kept.is_dir() {
        return Ok(kept);
    }
    let partial = backup_root.join(FAILED_DATA_PARTIAL);
    fs::create_dir_all(&partial)
        .map_err(|error| format!("Could not create {}: {error}", partial.display()))?;
    let wal = format!("{DATABASE}-wal");
    let shm = format!("{DATABASE}-shm");
    for name in [DATABASE, IDENTITIES, wal.as_str(), shm.as_str()] {
        let live = data.join(name);
        let copy = partial.join(name);
        if !live.exists() || copy.exists() {
            continue;
        }
        let linked =
            (name == DATABASE || name == IDENTITIES) && fs::hard_link(&live, &copy).is_ok();
        if !linked {
            fs::rename(&live, &copy).map_err(|error| {
                format!(
                    "Could not keep {} in {}: {error}",
                    live.display(),
                    partial.display()
                )
            })?;
        }
    }
    sync_directory(&partial);
    sync_directory(data);
    fs::rename(&partial, &kept)
        .map_err(|error| format!("Could not finish keeping the failed build's data: {error}"))?;
    sync_directory(backup_root);
    Ok(kept)
}

const DATABASE: &str = "operalibre.db";
const IDENTITIES: &str = "library-identities.json";

fn restore_copies(snapshot: &Path) -> PathBuf {
    snapshot.join("restore")
}

fn snapshot_data(data: &Path, snapshot: &Path) -> Result<(), String> {
    let prepared = restore_copies(snapshot);
    let result = (|| {
        fs::create_dir_all(snapshot)
            .map_err(|error| format!("Could not create {}: {error}", snapshot.display()))?;
        let database = data.join(DATABASE);
        if database.is_file() {
            let copy = snapshot.join(DATABASE);
            let target = copy
                .to_str()
                .ok_or_else(|| format!("{} is not a valid path.", copy.display()))?;
            open_database(&database)?
                .execute("VACUUM INTO ?1", [target])
                .map_err(|error| format!("Could not copy the database: {error}"))?;
            secure_file(&copy)?;
            sync_file(&copy)?;
            schema_version(&copy)?;
        }
        let identities = data.join(IDENTITIES);
        if identities.is_file() {
            let copy = snapshot.join(IDENTITIES);
            fs::copy(&identities, &copy)
                .map_err(|error| format!("Could not copy {IDENTITIES}: {error}"))?;
            secure_file(&copy)?;
            sync_file(&copy)?;
        }
        fs::create_dir_all(&prepared)
            .map_err(|error| format!("Could not create {}: {error}", prepared.display()))?;
        for name in [DATABASE, IDENTITIES] {
            let saved = snapshot.join(name);
            if saved.is_file() {
                let copy = prepared.join(name);
                fs::copy(&saved, &copy)
                    .map_err(|error| format!("Could not prepare {name} for rollback: {error}"))?;
                secure_file(&copy)?;
                sync_file(&copy)?;
            }
        }
        for directory in prepared
            .ancestors()
            .take_while(|directory| directory.starts_with(snapshot) || directory.starts_with(data))
        {
            sync_directory(directory);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(snapshot);
    }
    result
}

fn data_was_upgraded(data: &Path, snapshot: &Path) -> bool {
    let raised = |before: Result<i64, String>, after: Result<i64, String>| match (before, after) {
        (Ok(before), Ok(after)) => after > before,
        (Ok(_), Err(_)) => true,
        (Err(_), _) => false,
    };
    let saved_database = snapshot.join(DATABASE);
    let saved_identities = snapshot.join(IDENTITIES);
    (saved_database.is_file()
        && raised(
            schema_version(&saved_database),
            schema_version(&data.join(DATABASE)),
        ))
        || (saved_identities.is_file()
            && raised(
                identity_version(&saved_identities),
                identity_version(&data.join(IDENTITIES)),
            ))
}

fn restore_data(data: &Path, snapshot: &Path) -> Result<(), String> {
    let names: Vec<&str> = [DATABASE, IDENTITIES]
        .into_iter()
        .filter(|name| snapshot.join(name).is_file())
        .collect();
    let prepared = restore_copies(snapshot);
    let mut copied = Vec::new();
    let result = (|| {
        let mut sources = Vec::new();
        for name in &names {
            let ready = prepared.join(name);
            if ready.is_file() {
                sources.push(ready);
                continue;
            }
            let copy = data.join(format!("{name}.restoring"));
            copied.push(copy.clone());
            fs::copy(snapshot.join(name), &copy)
                .map_err(|error| format!("Could not copy back {name}: {error}"))?;
            secure_file(&copy)?;
            sync_file(&copy)?;
            sources.push(copy);
        }
        for (name, source) in names.iter().zip(&sources) {
            if *name == DATABASE {
                remove_if_exists(&data.join(format!("{DATABASE}-wal")))?;
                remove_if_exists(&data.join(format!("{DATABASE}-shm")))?;
            }
            move_required(source, &data.join(name))?;
        }
        Ok(())
    })();
    if result.is_err() {
        for copy in &copied {
            let _ = fs::remove_file(copy);
        }
    }
    sync_directory(data);
    result
}

fn open_database(path: &Path) -> Result<rusqlite::Connection, String> {
    rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|error| format!("Could not open {}: {error}", path.display()))
}

fn schema_version(database: &Path) -> Result<i64, String> {
    open_database(database)?
        .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
        .map_err(|error| {
            format!(
                "Could not read the schema of {}: {error}",
                database.display()
            )
        })
}

fn identity_version(path: &Path) -> Result<i64, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    rusqlite::Connection::open_in_memory()
        .and_then(|connection| {
            connection.query_row(
                "SELECT coalesce(json_extract(?1, '$.version'), 0)",
                [contents],
                |row| row.get(0),
            )
        })
        .map_err(|error| format!("Could not read the format of {}: {error}", path.display()))
}

fn sync_file(path: &Path) -> Result<(), String> {
    OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(|error| format!("Could not save {}: {error}", path.display()))
}

fn sync_directory(path: &Path) {
    #[cfg(unix)]
    if let Ok(directory) = fs::File::open(path) {
        let _ = directory.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn require_ready_start(outcome: StartOutcome) -> Result<(), String> {
    match outcome {
        StartOutcome::Ready => Ok(()),
        StartOutcome::StillStarting => Err(
            "The server did not finish loading its library before the startup timeout.".to_string(),
        ),
    }
}

fn remove_if_exists(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        fs::remove_dir_all(path)
            .map_err(|error| format!("Could not remove {}: {error}", path.display()))?;
    } else if path.exists() {
        fs::remove_file(path)
            .map_err(|error| format!("Could not remove {}: {error}", path.display()))?;
    }
    Ok(())
}

fn refresh_launchers(package_root: &Path, install_root: &Path) -> Result<(), String> {
    let updater_name = if cfg!(target_os = "windows") {
        "operalibre-updater.exe"
    } else {
        "operalibre-updater"
    };
    let updater = package_root.join(updater_name);
    if !updater.is_file() {
        return Err("The update launcher is missing.".to_string());
    }

    for name in launcher_names() {
        copy_launcher(&updater, &install_root.join(name))?;
    }
    Ok(())
}

fn launcher_names() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["Open OperaLibre.exe", "Stop OperaLibre.exe"]
    } else if cfg!(target_os = "macos") {
        &[
            "Open OperaLibre.app/Contents/MacOS/operalibre-launcher",
            "Stop OperaLibre.app/Contents/MacOS/operalibre-launcher",
        ]
    } else {
        &["open-operalibre", "stop-operalibre", "operalibre-service"]
    }
}

// A rollback must return the matching launcher too. The previous server
// may predate authenticated browser startup. Copy the binaries without
// moving a service executable out from under its supervisor.
fn save_launchers(install_root: &Path, backup_root: &Path) -> Result<(), String> {
    let backup = backup_root.join("launchers");
    for name in launcher_names() {
        let installed = install_root.join(name);
        match fs::symlink_metadata(&installed) {
            Ok(metadata) if metadata.is_file() => copy_launcher(&installed, &backup.join(name))?,
            Ok(_) => {
                return Err(format!(
                    "Expected a regular launcher at {}.",
                    installed.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let absent = backup.join(name).with_extension("absent");
                fs::create_dir_all(absent.parent().unwrap()).map_err(|error| error.to_string())?;
                fs::write(absent, []).map_err(|error| error.to_string())?;
            }
            Err(error) => {
                return Err(format!(
                    "Could not inspect {}: {error}",
                    installed.display()
                ));
            }
        }
    }
    Ok(())
}

fn restore_launchers(install_root: &Path, backup_root: &Path) -> Result<(), String> {
    for name in launcher_names() {
        let saved = backup_root.join("launchers").join(name);
        if saved.is_file() {
            copy_launcher(&saved, &install_root.join(name))?;
        } else if saved.with_extension("absent").is_file() {
            let installed = install_root.join(name);
            if let Err(error) = fs::remove_file(&installed)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                return Err(format!("Could not remove {}: {error}", installed.display()));
            }
        }
    }
    Ok(())
}

fn copy_launcher(source: &Path, destination: &Path) -> Result<(), String> {
    let parent = destination
        .parent()
        .ok_or_else(|| format!("{} has no parent folder.", destination.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    let temporary = destination.with_extension("new");
    fs::copy(source, &temporary).map_err(|error| {
        format!(
            "Could not refresh launcher {}: {error}",
            destination.display()
        )
    })?;
    set_executable(&temporary)?;
    fs::rename(&temporary, destination).map_err(|error| error.to_string())
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("Could not make {} executable: {error}", path.display()))
}

#[cfg(windows)]
fn set_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn stop_server(root: &Path) -> Result<(), String> {
    let pid_path = pid_path(root);
    let pid = match fs::read_to_string(&pid_path) {
        Ok(pid) => pid.trim().to_string(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("Could not read {}: {error}", pid_path.display())),
    };

    let pid_number = pid
        .parse::<u32>()
        .map_err(|_| "The saved server process ID is invalid.".to_string())?;
    if !process_is_running(pid_number) {
        let _ = fs::remove_file(pid_path);
        return Ok(());
    }
    if !process_is_operalibre_server(pid_number, root) {
        let _ = fs::remove_file(pid_path);
        return Err(format!(
            "The saved process ID {pid} no longer belongs to this OperaLibre installation. No process was stopped."
        ));
    }

    fs::remove_file(&pid_path)
        .map_err(|error| format!("Could not retire {}: {error}", pid_path.display()))?;
    if let Err(error) = signal_server(pid_number, false)
        && process_is_running(pid_number)
    {
        let _ = fs::write(&pid_path, &pid);
        let _ = secure_file(&pid_path);
        return Err(format!("Could not stop server process {pid}: {error}"));
    }

    if !wait_for_process_exit(pid_number, SHUTDOWN_CEILING) {
        append_log(
            root,
            &format!(
                "server process {pid} did not stop within {} seconds; killing it",
                SHUTDOWN_CEILING.as_secs()
            ),
        );
        let _ = signal_server(pid_number, true);
        if !wait_for_process_exit(pid_number, Duration::from_secs(5)) {
            if !pid_path.exists() {
                let _ = fs::write(&pid_path, &pid);
                let _ = secure_file(&pid_path);
            }
            return Err(format!(
                "Could not stop server process {pid}; it is still running after being killed."
            ));
        }
    }

    Ok(())
}

fn wait_for_process_exit(pid: u32, ceiling: Duration) -> bool {
    let deadline = Instant::now() + ceiling;
    loop {
        if !process_is_running(pid) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(PROCESS_POLL);
    }
}

#[cfg(unix)]
fn signal_server(pid: u32, force: bool) -> Result<(), String> {
    let signal = if force { "-KILL" } else { "-TERM" };
    let group = Command::new("kill")
        .args([signal, "--", &format!("-{pid}")])
        .stderr(Stdio::null())
        .status();
    if group.is_ok_and(|status| status.success()) {
        return Ok(());
    }
    match Command::new("kill")
        .args([signal, &pid.to_string()])
        .status()
    {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("the stop command exited with {status}")),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(windows)]
fn signal_server(pid: u32, _force: bool) -> Result<(), String> {
    match Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
    {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("the stop command exited with {status}")),
        Err(error) => Err(error.to_string()),
    }
}

fn configured_port(config_path: &Path) -> Option<u16> {
    port_from(configured_value(config_path, "port"), env::var("PORT").ok())
}

fn port_from(configured: Option<String>, environment: Option<String>) -> Option<u16> {
    [configured, environment]
        .into_iter()
        .flatten()
        .map(|value| value.trim().to_string())
        .find(|value| !value.is_empty())?
        .parse()
        .ok()
}

fn configured_value(config_path: &Path, key: &str) -> Option<String> {
    let contents = fs::read_to_string(config_path).ok()?;
    configured_value_in(&contents, key)
}

fn configured_value_in(contents: &str, key: &str) -> Option<String> {
    let wanted = key.to_ascii_lowercase().replace('-', "_");
    contents.lines().rev().find_map(|raw_line| {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let (candidate, value) = line.split_once('=')?;
        (candidate.trim().to_ascii_lowercase().replace('-', "_") == wanted)
            .then(|| unquote_config_value(value.trim()))
    })
}

fn unquote_config_value(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && bytes[0] == bytes[bytes.len() - 1]
        && (bytes[0] == b'"' || bytes[0] == b'\'')
    {
        return value[1..value.len() - 1].to_string();
    }
    value.to_string()
}

const UPDATE_TRIAL_ENV: &str = "OPERALIBRE_UPDATE_TRIAL";
const UPDATE_TRIAL_HEADER: &str = "X-OperaLibre-Update-Trial";

fn server_port(root: &Path) -> u16 {
    configured_port(&root.join("server.config")).unwrap_or(4920)
}

fn update_trial_token() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| format!("Could not create the update token: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Matches the server's `UPDATE_TRIAL_COMMITTED_FILE`.
fn trial_commit_record(root: &Path) -> PathBuf {
    data_dir(root).join("update-trial-committed")
}

/// What the commit record says about this update's trial. A matching record
/// means it may have accepted changes the pre-update snapshot lacks.
#[derive(Debug, PartialEq, Eq)]
enum CommitRecord {
    Absent,
    Matches,
    Unknown(String),
}

fn read_commit_record(root: &Path, token: &str) -> CommitRecord {
    let path = trial_commit_record(root);
    match fs::read(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => CommitRecord::Absent,
        Err(error) => CommitRecord::Unknown(format!("could not read {}: {error}", path.display())),
        Ok(recorded) if recorded == token.as_bytes() => CommitRecord::Matches,
        // The record was removed before the trial started, so anything else
        // is a damaged write, not an earlier update's.
        Ok(_) => CommitRecord::Unknown(format!("{} is not this update's", path.display())),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum AfterFailure {
    /// The trial never opened routes: restoring the snapshot loses nothing.
    RollBack,
    /// The trial committed and may have accepted changes.
    KeepCommitted,
    /// The trial may still be running, so nothing can be decided.
    LeaveRunning(String),
    /// Whether the trial opened routes is unknown.
    Uncertain(String),
}

fn after_failed_update(
    stopped: Result<(), String>,
    record: CommitRecord,
    commit_refused: bool,
) -> AfterFailure {
    if let Err(error) = stopped {
        return AfterFailure::LeaveRunning(error);
    }
    match record {
        CommitRecord::Absent => AfterFailure::RollBack,
        CommitRecord::Matches if !commit_refused => AfterFailure::KeepCommitted,
        // The trial publishes its record only as the last step of a commit,
        // so a refusal beside one means the two disagree.
        CommitRecord::Matches => AfterFailure::Uncertain(
            "the new server refused the commit but left its record".to_string(),
        ),
        CommitRecord::Unknown(reason) => AfterFailure::Uncertain(reason),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum TrialCommit {
    Committed,
    Unsupported,
}

/// What one commit request learned. Any complete status line is the trial's
/// decision; without one the commit may or may not have taken effect.
#[derive(Debug, PartialEq, Eq)]
enum CommitAnswer {
    Answered(Result<TrialCommit, String>),
    Unanswered(String),
}

const COMMIT_ATTEMPTS: u32 = 5;

#[derive(Debug, PartialEq, Eq)]
enum CommitFailure {
    /// The trial answered without committing.
    Refused(String),
    /// The trial never answered, so the commit may have taken effect.
    Unanswered(String),
}

impl CommitFailure {
    fn into_message(self) -> String {
        match self {
            Self::Refused(message) | Self::Unanswered(message) => message,
        }
    }
}

/// Commits are idempotent, so an unanswered one is asked again. If the trial
/// never answers, the caller's check of the commit record settles it.
fn commit_update_trial(port: u16, token: &str) -> Result<TrialCommit, CommitFailure> {
    let mut attempt = 1;
    loop {
        match request_trial_commit(port, token) {
            CommitAnswer::Answered(answer) => return answer.map_err(CommitFailure::Refused),
            CommitAnswer::Unanswered(error) if attempt >= COMMIT_ATTEMPTS => {
                return Err(CommitFailure::Unanswered(error));
            }
            CommitAnswer::Unanswered(_) => {
                attempt += 1;
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

fn request_trial_commit(port: u16, token: &str) -> CommitAnswer {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
        Ok(stream) => stream,
        Err(error) => {
            return CommitAnswer::Unanswered(format!(
                "Could not reach the new server to commit it: {error}"
            ));
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let request = format!(
        "POST /api/update-trial/commit HTTP/1.1\r\nHost: localhost\r\n{UPDATE_TRIAL_HEADER}: {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    if let Err(error) = stream.write_all(request.as_bytes()) {
        return CommitAnswer::Unanswered(format!("Could not commit the new server: {error}"));
    }
    let mut response = Vec::with_capacity(512);
    let _ = stream.take(16 * 1024).read_to_end(&mut response);
    parse_commit_response(&response)
}

fn parse_commit_response(response: &[u8]) -> CommitAnswer {
    let response = String::from_utf8_lossy(response);
    let status = response
        .split_once("\r\n")
        .and_then(|(line, _)| {
            let mut parts = line.split_whitespace();
            parts
                .next()
                .filter(|version| version.starts_with("HTTP/"))?;
            parts.next()
        })
        .filter(|status| status.len() == 3 && status.bytes().all(|byte| byte.is_ascii_digit()));
    match status {
        Some("204") => CommitAnswer::Answered(Ok(TrialCommit::Committed)),
        Some("404") => CommitAnswer::Answered(Ok(TrialCommit::Unsupported)),
        Some(status) => CommitAnswer::Answered(Err(format!(
            "The new server refused the commit ({status})."
        ))),
        None => CommitAnswer::Unanswered(
            "The new server closed the connection without answering the commit.".to_string(),
        ),
    }
}

fn connect_to_server(port: u16) -> std::io::Result<TcpStream> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&address, Duration::from_millis(250))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HealthFormat {
    Authenticated,
    ManagedTrial,
    ManagedRecovery,
}

fn server_readiness(
    root: &Path,
    port: u16,
    format: HealthFormat,
    child: Option<u32>,
) -> ServerReadiness {
    let Ok(mut stream) = connect_to_server(port) else {
        return ServerReadiness::Absent;
    };
    let Ok(local) = stream.local_addr() else {
        return ServerReadiness::Unverified;
    };
    let mut nonce = [0; 32];
    if getrandom::fill(&mut nonce).is_err() {
        return ServerReadiness::Unverified;
    }
    let challenge: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
    let request = format!(
        "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{}: {challenge}\r\nConnection: close\r\n\r\n",
        launcher_health::CHALLENGE
    );
    let timeout = Duration::from_millis(750);
    if stream.set_write_timeout(Some(timeout)).is_err()
        || stream.write_all(request.as_bytes()).is_err()
    {
        return ServerReadiness::Starting;
    }
    let deadline = Instant::now() + timeout;
    let mut response = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || stream.set_read_timeout(Some(remaining)).is_err() {
            return ServerReadiness::Starting;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) if response.len() + count <= 16 * 1024 => {
                response.extend_from_slice(&chunk[..count])
            }
            Ok(_) => return ServerReadiness::Unverified,
            Err(_) => return ServerReadiness::Starting,
        }
    }
    let Some(pid) = fs::read_to_string(pid_path(root))
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
    else {
        return ServerReadiness::Unverified;
    };
    if child.is_some_and(|expected| pid != expected) {
        return ServerReadiness::Unverified;
    }
    // A managed update can start an older build without opening a browser.
    // Only that launcher's own child may use the old health format.
    let Some(health) = parse_health_response(&response, format) else {
        return ServerReadiness::Unverified;
    };
    let legacy_child = format != HealthFormat::Authenticated
        && child == Some(pid)
        && health.launcher_proof.is_none();
    if !legacy_child {
        let Ok(public) = fs::read(data_dir(root).join(launcher_health::PUBLIC_KEY_FILE)) else {
            return ServerReadiness::Unverified;
        };
        if !verified_health(&health, &public, &challenge, pid, port, local.port()) {
            return ServerReadiness::Unverified;
        }
    }
    if health.catalogue_error {
        return ServerReadiness::Unavailable;
    }
    if !health.ready {
        return ServerReadiness::Starting;
    }
    if !process_is_operalibre_server(pid, root) {
        return ServerReadiness::Unverified;
    }
    ServerReadiness::Ready
}

fn parse_health_response(response: &[u8], format: HealthFormat) -> Option<launcher_health::Health> {
    let (headers, body) = std::str::from_utf8(response).ok()?.split_once("\r\n\r\n")?;
    let mut status = headers.lines().next()?.split_whitespace();
    if !matches!(status.next(), Some("HTTP/1.0" | "HTTP/1.1")) || status.next() != Some("200") {
        return None;
    }
    let health: launcher_health::Health = match serde_json::from_str(body) {
        Ok(health) => health,
        Err(_) if format == HealthFormat::ManagedRecovery => {
            // Older releases served health only after the library loaded.
            // Recognize their exact response only while restoring a child.
            let v: serde_json::Value = serde_json::from_str(body).ok()?;
            if v["ok"] != true {
                return None;
            }
            match v.as_object()?.len() {
                1 => {} // 0.2.1 through 0.3.5
                n @ (3 | 4)
                    if v["bookCount"].is_u64()
                        && !v["version"].as_str()?.is_empty()
                        && (n == 3 || v["libraryRoot"].is_string()) => {} // 0.1.2 through 0.2.0
                _ => return None,
            }
            launcher_health::Health {
                ok: true,
                ready: true,
                scanning: false,
                catalogue_error: false,
                server_id: String::new(),
                launcher_proof: None,
            }
        }
        Err(_) => return None,
    };
    (health.ok && (format != HealthFormat::Authenticated || !health.server_id.trim().is_empty()))
        .then_some(health)
}

fn verified_health(
    health: &launcher_health::Health,
    public: &[u8],
    challenge: &str,
    pid: u32,
    port: u16,
    client_port: u16,
) -> bool {
    let Ok(bytes) = public.try_into() else {
        return false;
    };
    let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(bytes) else {
        return false;
    };
    let Some(proof) = health.launcher_proof.as_deref() else {
        return false;
    };
    let Ok(signature) = ed25519_dalek::Signature::from_slice(proof) else {
        return false;
    };
    let message = health.message(challenge, pid, port, client_port);
    key.verify_strict(message.as_bytes(), &signature).is_ok()
}

fn open_browser(port: u16) -> Result<(), String> {
    if env::var_os("OPERALIBRE_NO_BROWSER").is_some() {
        return Ok(());
    }

    let url = format!("http://127.0.0.1:{port}");

    #[cfg(target_os = "windows")]
    let result = Command::new("cmd")
        .args(["/C", "start", "", &url])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();

    #[cfg(target_os = "macos")]
    let result = Command::new("open").arg(&url).spawn();

    #[cfg(all(unix, not(target_os = "macos")))]
    let result = Command::new("xdg-open").arg(&url).spawn();

    result
        .map(|_| ())
        .map_err(|error| format!("OperaLibre started, but the browser could not open: {error}"))
}

fn show_message(message: &str) {
    #[cfg(target_os = "windows")]
    {
        let script = "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show($env:OPERALIBRE_MESSAGE, 'OperaLibre')";
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
            .env("OPERALIBRE_MESSAGE", message)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    #[cfg(target_os = "macos")]
    {
        let escaped = message.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = Command::new("osascript")
            .args([
                "-e",
                &format!("display alert \"OperaLibre\" message \"{escaped}\""),
            ])
            .spawn();
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("sh")
            .args([
                "-c",
                "command -v zenity >/dev/null && zenity --error --title=OperaLibre --text=\"$1\" || true",
                "sh",
                message,
            ])
            .spawn();
    }
}

#[cfg(test)]
mod property_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn server_only_staging_leaves_web_and_absent_version_alone() {
        let root = std::env::temp_dir().join(format!(
            "operalibre-server-only-staging-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let install = root.join("install");
        let backup = root.join("backup");
        std::fs::create_dir_all(install.join("web")).unwrap();
        std::fs::create_dir_all(&backup).unwrap();
        std::fs::write(install.join(super::server_binary_name()), "old server").unwrap();
        std::fs::write(install.join("web/index.html"), "keep web").unwrap();

        super::stage_installed_files(&install, &backup, false).unwrap();
        assert!(!install.join(super::server_binary_name()).exists());
        assert_eq!(
            std::fs::read_to_string(backup.join(super::server_binary_name())).unwrap(),
            "old server"
        );
        assert_eq!(
            std::fs::read_to_string(install.join("web/index.html")).unwrap(),
            "keep web"
        );
        assert!(!backup.join("VERSION.txt").exists());
        assert!(backup.join(super::NO_VERSION_MARKER).is_file());
        assert!(!backup.join("web").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failing_to_record_a_missing_version_moves_nothing() {
        let root = scratch("staging-no-version-marker");
        let install = root.join("install");
        let backup = root.join("backup");
        std::fs::create_dir_all(install.join("web")).unwrap();
        std::fs::write(install.join(super::server_binary_name()), "old server").unwrap();
        std::fs::create_dir_all(backup.join(super::NO_VERSION_MARKER)).unwrap();

        assert!(super::stage_installed_files(&install, &backup, true).is_err());
        assert_eq!(
            std::fs::read_to_string(install.join(super::server_binary_name())).unwrap(),
            "old server"
        );
        assert!(install.join("web").is_dir());
        assert!(!backup.join(super::server_binary_name()).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_update_staging_restores_only_files_already_moved() {
        for failed_name in ["web", "VERSION.txt"] {
            let root = std::env::temp_dir().join(format!(
                "operalibre-staging-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let install = root.join("install");
            let backup = root.join("backup");
            std::fs::create_dir_all(install.join("web")).unwrap();
            std::fs::create_dir_all(backup.join(failed_name)).unwrap();
            std::fs::write(backup.join(failed_name).join("occupied"), "keep").unwrap();
            std::fs::write(install.join(super::server_binary_name()), "old server").unwrap();
            std::fs::write(install.join("web/index.html"), "old web").unwrap();
            std::fs::write(install.join("VERSION.txt"), "old version").unwrap();

            assert!(super::stage_installed_files(&install, &backup, true).is_err());
            assert_eq!(
                std::fs::read_to_string(install.join(super::server_binary_name())).unwrap(),
                "old server"
            );
            assert_eq!(
                std::fs::read_to_string(install.join("web/index.html")).unwrap(),
                "old web"
            );
            assert_eq!(
                std::fs::read_to_string(install.join("VERSION.txt")).unwrap(),
                "old version"
            );
            assert_eq!(
                std::fs::read_to_string(backup.join(failed_name).join("occupied")).unwrap(),
                "keep"
            );
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn completion_is_published_while_handoff_is_still_locked() {
        let root = std::env::temp_dir().join(format!(
            "operalibre-handoff-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("server.config"), "data_dir = state\n").unwrap();
        std::fs::write(root.join("VERSION.txt"), "0.3.7\n").unwrap();
        let lock = super::update_lock(&root).unwrap();
        let contender = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.join("state/update.lock"))
            .unwrap();
        assert!(contender.try_lock().is_err());
        assert!(!root.join("state/update-result.txt").exists());
        super::publish_update_result(&root, &Ok(())).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("state/update-result.txt")).unwrap(),
            "Succeeded: 0.3.7\n"
        );
        assert!(contender.try_lock().is_err());
        super::publish_update_result(&root, &Err("restored previous version".into())).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("state/update-result.txt")).unwrap(),
            "Failed: restored previous version\n"
        );
        drop(lock);
        contender.try_lock().unwrap();
        drop(contender);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replacing_a_launcher_preserves_an_open_old_inode() {
        let root = std::env::temp_dir().join(format!(
            "operalibre-launcher-copy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("source");
        let destination = root.join("launcher");
        std::fs::write(&source, "new launcher").unwrap();
        std::fs::write(&destination, "old launcher").unwrap();
        let mut old = std::fs::File::open(&destination).unwrap();
        super::copy_launcher(&source, &destination).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut old, &mut text).unwrap();
        assert_eq!(text, "old launcher");
        assert_eq!(
            std::fs::read_to_string(&destination).unwrap(),
            "new launcher"
        );
        drop(old);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "operalibre-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn launcher_backup_and_rollback_leave_unexpected_directories_alone() {
        let root = scratch("unexpected-launcher-directory");
        let backup = root.join("backup");
        let path = root.join(super::launcher_names()[0]);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("keep"), "existing").unwrap();
        assert!(super::save_launchers(&root, &backup).is_err());
        assert_eq!(fs::read_to_string(path.join("keep")).unwrap(), "existing");

        let install = root.join("install");
        super::save_launchers(&install, &backup).unwrap();
        let path = install.join(super::launcher_names()[0]);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("keep"), "added later").unwrap();
        assert!(super::restore_launchers(&install, &backup).is_err());
        assert_eq!(
            fs::read_to_string(path.join("keep")).unwrap(),
            "added later"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_update_in_the_same_second_keeps_the_rolled_back_generation() {
        let root = scratch("backup-same-second");
        let backups = root.join("update-backups");
        let failed = super::create_backup_generation(&backups, 100).unwrap();
        fs::write(failed.join("restore-required"), "kept for recovery").unwrap();
        let retry = super::create_backup_generation(&backups, 100).unwrap();
        assert_eq!(retry, backups.join("101"));
        assert_eq!(
            fs::read_to_string(failed.join("restore-required")).unwrap(),
            "kept for recovery"
        );
        assert_eq!(fs::read_dir(&retry).unwrap().count(), 0);
        let file = root.join("not-a-folder");
        fs::write(&file, "").unwrap();
        assert!(super::create_backup_generation(&file, 100).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pruning_preserves_current_generation_for_rollback() {
        let root = scratch("pruning-rollback");
        let backups = root.join("data/update-backups");
        fs::create_dir_all(root.join("web")).unwrap();
        fs::write(root.join("server.config"), "data_dir = data\n").unwrap();
        fs::write(root.join(super::server_binary_name()), "previous server").unwrap();
        fs::write(root.join("web/index.html"), "previous web").unwrap();
        fs::write(root.join("VERSION.txt"), "1.0.0").unwrap();
        let connection = seed_data(&root.join("data"), 4, r#"{"version":1}"#);
        drop(connection);
        for name in ["1", "2"] {
            let backup = backups.join(name);
            super::update_backups::create_generation(&backup).unwrap();
            fs::write(backup.join(super::server_binary_name()), "older server").unwrap();
            super::update_backups::complete_and_prune(&backup).unwrap();
        }
        let current = backups.join("3");
        super::update_backups::create_generation(&current).unwrap();
        super::prepare_update(&root, &current, true).unwrap();
        let frontend = backups.join("4-frontend");
        super::update_backups::create_generation(&frontend).unwrap();
        fs::write(frontend.join("web"), "previous frontend").unwrap();
        super::update_backups::complete_and_prune(&frontend).unwrap();
        assert!(!backups.join("1").exists());
        assert!(backups.join("2").is_dir());
        assert!(current.join("data/operalibre.db").is_file());
        let data = root.join("data");
        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute_batch("UPDATE schema_version SET version = 5; INSERT INTO progress VALUES ('failed-build', 60);")
            .unwrap();
        fs::write(data.join("library-identities.json"), r#"{"version":2}"#).unwrap();
        assert!(super::data_was_upgraded(&data, &current.join("data")));
        super::roll_back_data(&root, &data, &current).unwrap();
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        assert_eq!(progress_books(&data), ["before-update"]);
        assert_eq!(
            fs::read_to_string(data.join("library-identities.json")).unwrap(),
            r#"{"version":1}"#
        );
        assert_eq!(
            super::schema_version(&current.join("failed-data/operalibre.db")),
            Ok(5)
        );
        for name in [super::server_binary_name(), "web", "VERSION.txt"] {
            super::restore_backed_up(&current.join(name), &root.join(name)).unwrap();
        }
        assert_eq!(
            fs::read_to_string(root.join(super::server_binary_name())).unwrap(),
            "previous server"
        );
        assert_eq!(
            fs::read_to_string(root.join("web/index.html")).unwrap(),
            "previous web"
        );
        assert_eq!(
            fs::read_to_string(root.join("VERSION.txt")).unwrap(),
            "1.0.0"
        );
        fs::remove_dir_all(root).unwrap();
    }

    fn seed_data(data: &Path, schema: i64, identities: &str) -> rusqlite::Connection {
        fs::create_dir_all(data).unwrap();
        let connection = rusqlite::Connection::open(data.join("operalibre.db")).unwrap();
        connection
            .execute_batch(&format!(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE schema_version (version INTEGER NOT NULL);
                 INSERT INTO schema_version VALUES ({schema});
                 CREATE TABLE progress (book TEXT PRIMARY KEY, seconds REAL NOT NULL);
                 INSERT INTO progress VALUES ('before-update', 120);"
            ))
            .unwrap();
        fs::write(data.join("library-identities.json"), identities).unwrap();
        connection
    }

    fn progress_books(data: &Path) -> Vec<String> {
        let connection = rusqlite::Connection::open(data.join("operalibre.db")).unwrap();
        let mut statement = connection
            .prepare("SELECT book FROM progress ORDER BY book")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn rollback_restores_data_a_failed_build_upgraded() {
        let root = scratch("data-upgraded");
        let data = root.join("data");
        let snapshot = root.join("snapshot");
        let live = seed_data(&data, 4, "{\"version\":1,\"books\":[]}");
        live.execute_batch(
            "PRAGMA wal_autocheckpoint = 0; INSERT INTO progress VALUES ('in-wal', 30);",
        )
        .unwrap();
        super::snapshot_data(&data, &snapshot).unwrap();
        live.execute_batch(
            "UPDATE schema_version SET version = 5; INSERT INTO progress VALUES ('new-build', 60);",
        )
        .unwrap();
        drop(live);
        fs::write(data.join("library-identities.json"), "{\"version\":2}").unwrap();

        assert!(super::data_was_upgraded(&data, &snapshot));
        super::restore_data(&data, &snapshot).unwrap();
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        assert_eq!(progress_books(&data), ["before-update", "in-wal"]);
        assert_eq!(
            fs::read_to_string(data.join("library-identities.json")).unwrap(),
            "{\"version\":1,\"books\":[]}"
        );
        assert!(!super::data_was_upgraded(&data, &snapshot));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_restore_that_stops_partway_keeps_the_snapshot_for_another_try() {
        let root = scratch("data-partial-restore");
        let data = root.join("data");
        let snapshot = root.join("snapshot");
        drop(seed_data(&data, 4, "{\"version\":1}"));
        super::snapshot_data(&data, &snapshot).unwrap();
        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute("UPDATE schema_version SET version = 5", [])
            .unwrap();
        let identities = data.join("library-identities.json");
        fs::remove_file(&identities).unwrap();
        fs::create_dir_all(identities.join("blocked")).unwrap();
        assert!(super::restore_data(&data, &snapshot).is_err());
        assert_eq!(
            super::schema_version(&snapshot.join("operalibre.db")),
            Ok(4)
        );
        assert_eq!(
            fs::read_to_string(snapshot.join("library-identities.json")).unwrap(),
            "{\"version\":1}"
        );
        assert!(!data.join("library-identities.json.restoring").exists());
        assert!(
            super::restore_copies(&snapshot)
                .join("library-identities.json")
                .is_file()
        );

        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute("UPDATE schema_version SET version = 5", [])
            .unwrap();
        fs::remove_dir_all(&identities).unwrap();
        fs::write(&identities, "{\"version\":2}").unwrap();
        assert!(super::data_was_upgraded(&data, &snapshot));
        super::restore_data(&data, &snapshot).unwrap();
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        assert_eq!(super::identity_version(&identities), Ok(1));
        assert_eq!(progress_books(&data), ["before-update"]);
        assert!(snapshot.join("operalibre.db").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_data_goes_back_even_when_nothing_else_can_be_recorded() {
        let root = scratch("data-rollback-records");
        let data = root.join("data");
        let backup = root.join("backup");
        drop(seed_data(&data, 4, "{\"version\":1}"));
        super::snapshot_data(&data, &backup.join("data")).unwrap();
        super::prepare_rollback_records(&backup).unwrap();
        assert!(backup.join(super::FAILED_DATA_PARTIAL).is_dir());
        assert!(backup.join(super::RESTORE_PENDING).is_file());
        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute("UPDATE schema_version SET version = 5", [])
            .unwrap();

        fs::remove_file(backup.join(super::RESTORE_PENDING)).unwrap();
        fs::create_dir_all(backup.join(super::RESTORE_REQUIRED).join("blocked")).unwrap();
        fs::write(backup.join(super::FAILED_DATA), b"blocked").unwrap();
        super::roll_back_data(&root, &data, &backup).unwrap();
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_second_rollback_never_mixes_restored_files_into_the_kept_data() {
        let root = scratch("data-rollback-twice");
        let data = root.join("data");
        let backup = root.join("backup");
        drop(seed_data(&data, 4, "{\"version\":1}"));
        super::snapshot_data(&data, &backup.join("data")).unwrap();
        super::prepare_rollback_records(&backup).unwrap();
        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute("UPDATE schema_version SET version = 5", [])
            .unwrap();
        fs::write(data.join("library-identities.json"), "{\"version\":2}").unwrap();
        let partial = backup.join(super::FAILED_DATA_PARTIAL);
        fs::write(backup.join(super::FAILED_DATA), b"blocked").unwrap();
        super::roll_back_data(&root, &data, &backup).unwrap();
        assert_eq!(
            super::identity_version(&data.join("library-identities.json")),
            Ok(1)
        );
        assert!(backup.join(super::RESTORE_REQUIRED).is_file());

        fs::write(data.join("operalibre.db-wal"), b"previous build wal").unwrap();
        fs::remove_file(backup.join(super::FAILED_DATA)).unwrap();
        super::roll_back_data(&root, &data, &backup).unwrap();
        assert_eq!(
            super::identity_version(&partial.join("library-identities.json")),
            Ok(2)
        );
        assert!(!partial.join("operalibre.db-wal").exists());
        assert!(!backup.join(super::FAILED_DATA).exists());
        assert_eq!(super::schema_version(&partial.join("operalibre.db")), Ok(5));
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        assert!(!data.join("operalibre.db-wal").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_rollback_records_its_restore_with_a_rename() {
        let root = scratch("data-rollback-marker");
        let data = root.join("data");
        let backup = root.join("backup");
        drop(seed_data(&data, 4, "{\"version\":1}"));
        super::snapshot_data(&data, &backup.join("data")).unwrap();
        super::prepare_rollback_records(&backup).unwrap();
        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute("UPDATE schema_version SET version = 5", [])
            .unwrap();

        super::roll_back_data(&root, &data, &backup).unwrap();
        assert!(backup.join(super::RESTORE_REQUIRED).is_file());
        assert!(!backup.join(super::RESTORE_PENDING).exists());
        assert!(
            backup
                .join(super::FAILED_DATA)
                .join("operalibre.db")
                .is_file()
        );
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_failed_builds_data_is_kept_before_the_snapshot_goes_back() {
        let root = scratch("data-failed-kept");
        let data = root.join("data");
        let backup = root.join("backup");
        let snapshot = backup.join("data");
        drop(seed_data(&data, 4, "{\"version\":1}"));
        super::snapshot_data(&data, &snapshot).unwrap();
        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute_batch(
                "UPDATE schema_version SET version = 5; INSERT INTO progress VALUES ('new-build', 60);",
            )
            .unwrap();
        fs::write(data.join("library-identities.json"), "{\"version\":2}").unwrap();
        fs::write(data.join("operalibre.db-wal"), b"failed build wal").unwrap();
        fs::write(data.join("operalibre.db-shm"), b"failed build shm").unwrap();

        let kept = super::preserve_failed_data(&data, &backup).unwrap();
        assert_eq!(kept, backup.join("failed-data"));
        assert!(!backup.join("failed-data.partial").exists());
        assert!(!data.join("operalibre.db-wal").exists());
        assert!(!data.join("operalibre.db-shm").exists());
        assert_eq!(
            fs::read(kept.join("operalibre.db-wal")).unwrap(),
            b"failed build wal"
        );
        super::restore_data(&data, &snapshot).unwrap();

        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        assert_eq!(progress_books(&data), ["before-update"]);
        fs::remove_file(kept.join("operalibre.db-wal")).unwrap();
        fs::remove_file(kept.join("operalibre.db-shm")).unwrap();
        assert_eq!(super::schema_version(&kept.join("operalibre.db")), Ok(5));
        assert_eq!(progress_books(&kept), ["before-update", "new-build"]);
        assert_eq!(
            super::identity_version(&kept.join("library-identities.json")),
            Ok(2)
        );
        assert_eq!(super::preserve_failed_data(&data, &backup).unwrap(), kept);
        assert_eq!(super::schema_version(&kept.join("operalibre.db")), Ok(5));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn keeping_the_failed_data_resumes_after_an_interruption() {
        let root = scratch("data-failed-resume");
        let data = root.join("data");
        let backup = root.join("backup");
        drop(seed_data(&data, 5, "{\"version\":2}"));
        fs::write(data.join("operalibre.db-wal"), b"failed build wal").unwrap();
        let partial = backup.join("failed-data.partial");
        fs::create_dir_all(&partial).unwrap();
        fs::hard_link(data.join("operalibre.db"), partial.join("operalibre.db")).unwrap();

        let kept = super::preserve_failed_data(&data, &backup).unwrap();
        assert!(!partial.exists());
        assert_eq!(
            fs::read(kept.join("operalibre.db-wal")).unwrap(),
            b"failed build wal"
        );
        fs::remove_file(kept.join("operalibre.db-wal")).unwrap();
        assert_eq!(super::schema_version(&kept.join("operalibre.db")), Ok(5));
        assert!(kept.join("library-identities.json").is_file());
        assert!(data.join("operalibre.db").is_file());
        assert!(data.join("library-identities.json").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn putting_back_a_backup_twice_keeps_what_the_first_run_restored() {
        let root = scratch("restore-backed-up");
        fs::create_dir_all(&root).unwrap();
        let backup = root.join("backup-server");
        let installed = root.join("server");
        fs::write(&backup, "previous build").unwrap();
        fs::write(&installed, "failed build").unwrap();

        super::restore_backed_up(&backup, &installed).unwrap();
        assert_eq!(fs::read_to_string(&installed).unwrap(), "previous build");
        super::restore_backed_up(&backup, &installed).unwrap();
        assert_eq!(fs::read_to_string(&installed).unwrap(), "previous build");
        fs::remove_file(&installed).unwrap();
        assert!(super::restore_backed_up(&backup, &installed).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_clear_commit_answer_counts() {
        use super::{CommitAnswer, TrialCommit, parse_commit_response};
        let answered = |response: &[u8]| match parse_commit_response(response) {
            CommitAnswer::Answered(answer) => answer,
            CommitAnswer::Unanswered(error) => panic!("{error}"),
        };
        assert_eq!(
            answered(b"HTTP/1.1 204 No Content\r\n\r\n"),
            Ok(TrialCommit::Committed)
        );
        assert_eq!(
            answered(b"HTTP/1.1 404 Not Found\r\n\r\n{}"),
            Ok(TrialCommit::Unsupported)
        );
        assert!(answered(b"HTTP/1.1 403 Forbidden\r\n\r\n").is_err());
        assert!(answered(b"HTTP/1.1 500 Internal Server Error\r\n\r\n").is_err());
        // A reply cut off before its status line leaves the commit unknown.
        for lost in [&b""[..], b"HTTP/1.1 2", b"HTTP/1.1 204", b"garbage\r\n"] {
            assert!(
                matches!(parse_commit_response(lost), CommitAnswer::Unanswered(_)),
                "{}",
                String::from_utf8_lossy(lost)
            );
        }
    }

    #[test]
    fn a_commit_record_counts_only_when_it_is_exactly_this_updates() {
        use super::{CommitRecord, read_commit_record, trial_commit_record};
        let root = scratch("trial-commit-record");
        fs::create_dir_all(root.join("data")).unwrap();
        let record = trial_commit_record(&root);
        assert_eq!(
            read_commit_record(&root, "this-token"),
            CommitRecord::Absent
        );
        fs::write(&record, "this-token").unwrap();
        assert_eq!(
            read_commit_record(&root, "this-token"),
            CommitRecord::Matches
        );
        for damaged in [&b"earlier-token"[..], b"this-tok", b"this-token\n", b""] {
            fs::write(&record, damaged).unwrap();
            assert!(matches!(
                read_commit_record(&root, "this-token"),
                CommitRecord::Unknown(_)
            ));
        }
        fs::remove_file(&record).unwrap();
        fs::create_dir(&record).unwrap();
        assert!(matches!(
            read_commit_record(&root, "this-token"),
            CommitRecord::Unknown(_)
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn only_a_stopped_trial_with_no_record_is_rolled_back() {
        use super::{AfterFailure, CommitRecord, after_failed_update};
        let stopped = || Ok(());
        assert_eq!(
            after_failed_update(stopped(), CommitRecord::Absent, false),
            AfterFailure::RollBack
        );
        assert_eq!(
            after_failed_update(stopped(), CommitRecord::Absent, true),
            AfterFailure::RollBack
        );
        assert_eq!(
            after_failed_update(stopped(), CommitRecord::Matches, false),
            AfterFailure::KeepCommitted
        );
        assert!(matches!(
            after_failed_update(stopped(), CommitRecord::Matches, true),
            AfterFailure::Uncertain(_)
        ));
        assert!(matches!(
            after_failed_update(stopped(), CommitRecord::Unknown("damaged".into()), false),
            AfterFailure::Uncertain(_)
        ));
        // A trial that may still be running could commit after any check.
        for record in [CommitRecord::Absent, CommitRecord::Matches] {
            assert!(matches!(
                after_failed_update(Err("still running".into()), record, false),
                AfterFailure::LeaveRunning(_)
            ));
        }
    }

    #[test]
    fn an_uncertain_rollback_leaves_upgraded_data_and_its_snapshot() {
        let root = scratch("uncertain-rollback");
        let data = root.join("data");
        let backup = data.join("update-backups/1");
        fs::create_dir_all(&backup).unwrap();
        let live = seed_data(&data, 4, r#"{"version":1}"#);
        super::snapshot_data(&data, &backup.join("data")).unwrap();
        super::prepare_rollback_records(&backup).unwrap();
        live.execute_batch(
            "UPDATE schema_version SET version = 5; INSERT INTO progress VALUES ('after-commit', 60);",
        )
        .unwrap();
        drop(live);
        fs::write(data.join("library-identities.json"), r#"{"version":2}"#).unwrap();

        assert!(super::rollback_update(&root, &backup, false, false).is_err());
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(5));
        assert_eq!(progress_books(&data), ["after-commit", "before-update"]);
        assert!(backup.join("data/operalibre.db").is_file());
        assert!(!backup.join("restore-required").exists());
        assert!(!backup.join("failed-data").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn update_trial_tokens_are_long_and_fresh() {
        let first = super::update_trial_token().unwrap();
        assert_eq!(first.len(), 64);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, super::update_trial_token().unwrap());
    }

    #[test]
    fn rollback_restores_from_copies_prepared_before_the_swap() {
        let root = scratch("data-prepared-restore");
        let data = root.join("data");
        let snapshot = root.join("snapshot");
        drop(seed_data(&data, 4, "{\"version\":1}"));
        super::snapshot_data(&data, &snapshot).unwrap();
        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute("UPDATE schema_version SET version = 5", [])
            .unwrap();
        fs::write(data.join("library-identities.json"), "{\"version\":2}").unwrap();
        for name in ["operalibre.db", "library-identities.json"] {
            fs::create_dir_all(data.join(format!("{name}.restoring")).join("blocked")).unwrap();
        }
        super::restore_data(&data, &snapshot).unwrap();
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        assert_eq!(
            super::identity_version(&data.join("library-identities.json")),
            Ok(1)
        );
        assert_eq!(progress_books(&data), ["before-update"]);

        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute("UPDATE schema_version SET version = 5", [])
            .unwrap();
        assert!(super::restore_data(&data, &snapshot).is_err());
        for name in ["operalibre.db", "library-identities.json"] {
            fs::remove_dir_all(data.join(format!("{name}.restoring"))).unwrap();
        }
        super::restore_data(&data, &snapshot).unwrap();
        assert_eq!(super::schema_version(&data.join("operalibre.db")), Ok(4));
        assert!(!data.join("operalibre.db.restoring").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failure_preparing_restore_copies_stops_the_update_before_the_swap() {
        let install = scratch("data-prepare-failure");
        let backup = install.join("data/update-backups/1");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join("server.config"), "data_dir = data\n").unwrap();
        fs::write(install.join(super::server_binary_name()), "old server").unwrap();
        fs::write(install.join("VERSION.txt"), "old version").unwrap();
        drop(seed_data(&install.join("data"), 4, "{\"version\":1}"));
        fs::create_dir_all(backup.join("data")).unwrap();
        fs::write(super::restore_copies(&backup.join("data")), "occupied").unwrap();

        assert!(super::prepare_update(&install, &backup, false).is_err());
        assert_eq!(
            fs::read_to_string(install.join(super::server_binary_name())).unwrap(),
            "old server"
        );
        assert_eq!(
            fs::read_to_string(install.join("VERSION.txt")).unwrap(),
            "old version"
        );
        assert!(!backup.join(super::server_binary_name()).exists());
        assert!(!backup.join("data").exists());
        assert_eq!(
            super::schema_version(&install.join("data/operalibre.db")),
            Ok(4)
        );
        fs::remove_dir_all(install).unwrap();
    }

    #[test]
    fn rollback_keeps_data_the_previous_build_still_reads() {
        let root = scratch("data-compatible");
        let data = root.join("data");
        let snapshot = root.join("snapshot");
        drop(seed_data(&data, 4, "{\"books\":[]}"));
        super::snapshot_data(&data, &snapshot).unwrap();
        rusqlite::Connection::open(data.join("operalibre.db"))
            .unwrap()
            .execute("INSERT INTO progress VALUES ('new-build', 60)", [])
            .unwrap();
        assert!(!super::data_was_upgraded(&data, &snapshot));

        fs::write(data.join("library-identities.json"), "{\"version\":1}").unwrap();
        assert!(super::data_was_upgraded(&data, &snapshot));
        fs::write(data.join("library-identities.json"), "{\"books\":[]}").unwrap();
        fs::write(data.join("operalibre.db"), "not a database").unwrap();
        assert!(super::data_was_upgraded(&data, &snapshot));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_snapshot_leaves_nothing_to_roll_back_to() {
        let root = scratch("data-snapshot-failure");
        let data = root.join("data");
        let snapshot = root.join("snapshot");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("library-identities.json"), "{}").unwrap();
        fs::write(data.join("operalibre.db"), "not a database").unwrap();
        assert!(super::snapshot_data(&data, &snapshot).is_err());
        assert!(!snapshot.exists());
        assert!(!super::data_was_upgraded(&data, &snapshot));

        fs::remove_file(data.join("operalibre.db")).unwrap();
        super::snapshot_data(&data, &snapshot).unwrap();
        assert!(!data.join("operalibre.db").exists());
        fs::remove_dir_all(root).unwrap();
    }

    use super::{
        HealthFormat, configured_value_in, data_dir, named_update_argument,
        optional_named_update_argument, parse_health_response, process_command_matches,
        verified_health,
    };
    use std::{ffi::OsString, fs, path::Path};

    #[test]
    fn only_one_matching_pair_of_quotes_is_stripped_like_the_server() {
        for (value, expected) in [
            ("\"state\"", "state"),
            ("'state'", "state"),
            ("\"state'", "\"state'"),
            ("\"\"state\"\"", "\"state\""),
            ("\"", "\""),
        ] {
            assert_eq!(
                configured_value_in(&format!("data_dir = {value}\n"), "data_dir").as_deref(),
                Some(expected),
                "{value}"
            );
        }
    }

    #[test]
    fn data_dir_follows_server_config() {
        let root = scratch("data-dir");
        fs::create_dir_all(&root).unwrap();
        let config = root.join("server.config");

        assert_eq!(data_dir(&root), root.join("data"));

        fs::write(&config, "port = 4000\ndata_dir = state/live\n").unwrap();
        assert_eq!(data_dir(&root), root.join("state/live"));

        let absolute = root.join("elsewhere");
        fs::write(&config, format!("data_dir = {}\n", absolute.display())).unwrap();
        assert_eq!(data_dir(&root), absolute);

        fs::write(&config, "data_dir =\n").unwrap();
        assert_eq!(data_dir(&root), root.join("data"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn update_arguments_handle_optional_flags_and_paths_with_spaces() {
        let arguments = [
            OsString::from("operalibre-updater"),
            OsString::from("--apply-update"),
            OsString::from("/tmp/update package"),
            OsString::from("--install-root"),
            OsString::from("/Applications/Opera Libre"),
        ];
        assert_eq!(optional_named_update_argument(&arguments, "--layout"), None);
        assert_eq!(
            named_update_argument(&arguments, "--install-root").unwrap(),
            OsString::from("/Applications/Opera Libre")
        );
    }

    #[test]
    fn process_verification_requires_the_exact_server_executable() {
        let expected = Path::new("/Applications/Opera Libre/operalibre-server");
        assert!(process_command_matches(
            "/Applications/Opera Libre/operalibre-server",
            expected
        ));
        assert!(process_command_matches(
            "/Applications/Opera Libre/operalibre-server --config server.config",
            expected
        ));
        assert!(!process_command_matches(
            "/Applications/Opera Libre/operalibre-server-helper",
            expected
        ));
        assert!(!process_command_matches(
            "/usr/bin/python server.py",
            expected
        ));
    }

    /// Runs as the server in the test below.
    #[cfg(windows)]
    #[test]
    #[ignore = "waits to be stopped"]
    fn stand_in_server() {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }

    #[cfg(windows)]
    #[test]
    fn stop_ends_this_installations_server_and_leaves_others_running() {
        use super::{pid_path, server_binary_name, stop_server};

        let start = |root: &Path| {
            let server = root.join(server_binary_name());
            fs::create_dir_all(root.join("data")).unwrap();
            fs::copy(std::env::current_exe().unwrap(), &server).unwrap();
            let child = std::process::Command::new(&server)
                .args(["--ignored", "--exact", "tests::stand_in_server"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            fs::write(pid_path(root), child.id().to_string()).unwrap();
            child
        };
        let root = scratch("stop");
        let ours = root.join("Op\u{e9}ra Libre");
        let theirs = root.join("Another one");
        let mut our_server = start(&ours);
        let mut their_server = start(&theirs);

        // A process ID that Windows has given to another program since.
        fs::write(pid_path(&ours), their_server.id().to_string()).unwrap();
        let refused = stop_server(&ours);
        let left_alone = their_server.try_wait().unwrap().is_none();
        fs::write(pid_path(&ours), our_server.id().to_string()).unwrap();
        let stopped = stop_server(&ours);
        let ended = our_server.try_wait().unwrap().is_some();

        for server in [&mut our_server, &mut their_server] {
            let _ = server.kill();
            let _ = server.wait();
        }
        let _ = fs::remove_dir_all(&root);
        assert!(refused.unwrap_err().contains("No process was stopped"));
        assert!(left_alone);
        assert_eq!(stopped, Ok(()));
        assert!(ended);
    }

    #[test]
    fn health_response_requires_a_published_catalogue() {
        let legacy = b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":true,\"ready\":true}";
        assert!(parse_health_response(legacy, HealthFormat::Authenticated).is_none());
        assert!(
            parse_health_response(legacy, HealthFormat::ManagedRecovery)
                .unwrap()
                .ready
        );
        for body in [
            r#"{"ok":true,"libraryRoot":"books","bookCount":2,"version":"0.1.2"}"#,
            r#"{"ok":true,"bookCount":0,"version":"0.2.0"}"#,
            r#"{"ok":true}"#,
        ] {
            let response = format!("HTTP/1.1 200 OK\r\n\r\n{body}");
            let synchronous = response.as_bytes();
            assert!(parse_health_response(synchronous, HealthFormat::Authenticated).is_none());
            assert!(parse_health_response(synchronous, HealthFormat::ManagedTrial).is_none());
            assert!(
                parse_health_response(synchronous, HealthFormat::ManagedRecovery)
                    .unwrap()
                    .ready
            );
        }
        for body in [
            r#"{"ok":false}"#,
            r#"{"ok":true,"bookCount":0,"version":"0.2.0","other":true}"#,
            r#"{}"#,
            r#"{"ok":true,"scanning":false}"#,
            r#"{"ok":true,"serverId":"a","catalogueError":false,"scanning":false,"nested":{"ready":true}}"#,
            r#"{"ok":true,"serverId":"a","catalogueError":false,"scanning":false,"ready":"true"}"#,
            r#"{"ok":true,"serverId":"a","catalogueError":false,"scanning":false,"ready":true,"ready":false}"#,
            r#"{"ok":false,"serverId":"a","catalogueError":false,"scanning":false,"ready":true}"#,
        ] {
            let response = format!("HTTP/1.1 200 OK\r\n\r\n{body}");
            for format in [
                HealthFormat::Authenticated,
                HealthFormat::ManagedTrial,
                HealthFormat::ManagedRecovery,
            ] {
                assert!(parse_health_response(response.as_bytes(), format).is_none());
            }
        }
        assert!(
            parse_health_response(
                b"HTTP/1.1 503 Error 200 Fallback\r\n\r\n{}",
                HealthFormat::Authenticated
            )
            .is_none()
        );
    }

    #[test]
    fn only_the_current_signed_health_response_matches_the_launcher() {
        use ed25519_dalek::{Signer, SigningKey};
        let mut health = parse_health_response(
            b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":true,\"serverId\":\"fixture\",\"scanning\":false,\"ready\":true,\"catalogueError\":false}", HealthFormat::Authenticated
        ).unwrap();
        let key = SigningKey::from_bytes(&[27; 32]);
        let public = key.verifying_key().to_bytes();
        let verify = |health: &launcher_health::Health| {
            verified_health(health, &public, "request", 41, 4920, 50000)
        };
        assert!(!verify(&health));
        let message = health.message("request", 41, 4920, 50000);
        health.launcher_proof = Some(key.sign(message.as_bytes()).to_bytes().to_vec());
        assert!(verify(&health));
        assert!(!verified_health(
            &health, &public, "another", 41, 4920, 50000
        ));
        assert!(!verified_health(
            &health, &public, "request", 42, 4920, 50000
        ));
        assert!(!verified_health(
            &health, &public, "request", 41, 4921, 50000
        ));
        assert!(!verified_health(
            &health, &public, "request", 41, 4920, 50001
        ));
        health.ready = false;
        assert!(!verify(&health));
    }
}
