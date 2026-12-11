use std::path::Path;
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::render::Failure;

pub const WORK: &str = "OBSCURA_VIDEO_WORK_DIR";
pub const STAGE: &str = "OBSCURA_VIDEO_STAGE";
pub const OWNER: &str = "OBSCURA_VIDEO_PARENT";
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

fn stop_worker(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(not(unix))]
    let _ = child.kill();
    let _ = child.wait();
    #[cfg(target_os = "linux")]
    loop {
        let result = unsafe { libc::waitpid(-(child.id() as i32), std::ptr::null_mut(), 0) };
        if result < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
    }
}

/// Memory accounting of the cgroup v2 group this process runs in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Memory {
    oom_kills: Option<u64>,
    limit: Option<u64>,
}

#[cfg(target_os = "linux")]
fn memory() -> Memory {
    let file = |name: &str| {
        let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
        let group = groups.lines().find_map(|line| line.strip_prefix("0::"))?;
        std::fs::read_to_string(Path::new("/sys/fs/cgroup").join(group.trim_start_matches('/')).join(name)).ok()
    };
    Memory {
        oom_kills: file("memory.events").and_then(|events| {
            events.lines().find_map(|line| line.strip_prefix("oom_kill ")?.trim().parse().ok())
        }),
        limit: file("memory.max").and_then(|max| max.trim().parse().ok()),
    }
}

#[cfg(not(target_os = "linux"))]
fn memory() -> Memory {
    Memory::default()
}

fn exit_cause(status: ExitStatus, before: Memory, after: Memory) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let oom = matches!((before.oom_kills, after.oom_kills), (Some(a), Some(b)) if b > a);
            if signal == libc::SIGKILL && oom {
                return match after.limit {
                    Some(limit) => format!(
                        "The renderer ran out of memory: the kernel stopped it at the memory limit of {limit} bytes ({:.1} MiB).",
                        limit as f64 / 1048576.0
                    ),
                    None => "The renderer ran out of memory: the kernel stopped it with signal 9 (SIGKILL).".into(),
                };
            }
            let name = unsafe { std::ffi::CStr::from_ptr(libc::strsignal(signal)) };
            return format!("The renderer ended by signal {signal} ({}).", name.to_string_lossy());
        }
    }
    match status.code() {
        Some(code) => format!("The renderer exited with status {code}."),
        None => format!("The renderer ended: {status}."),
    }
}

fn writable_dir(dir: &Path) -> std::io::Result<()> {
    if !std::fs::metadata(dir)?.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotADirectory, format!("{} is not a directory", dir.display())));
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
        if unsafe { libc::access(name.as_ptr(), libc::W_OK | libc::X_OK) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn supervise(output: Option<&Path>, timeout: Duration) -> Result<Option<ExitStatus>, Failure> {
    #[cfg(unix)]
    if std::env::var(OWNER)
        .ok()
        .and_then(|s| s.parse::<i32>().ok())
        == Some(unsafe { libc::getppid() })
        && std::env::var_os(WORK).is_some()
    {
        return Ok(None);
    }
    #[cfg(not(unix))]
    if std::env::var_os(OWNER).is_some() {
        return Ok(None);
    }

    // The output directory can be saved during a render, so it receives only the finished file.
    let stage = output
        .map(|out| {
            let dir = out
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            writable_dir(dir)?;
            tempfile::Builder::new()
                .prefix(".obscura-video-")
                .suffix(".partial")
                .make_in(dir, |_| Ok(()))
                .map(tempfile::NamedTempFile::into_temp_path)
        })
        .transpose()
        .map_err(Failure::encode)?;
    let work = tempfile::Builder::new()
        .prefix(".obscura-video-")
        .tempdir()
        .map_err(Failure::encode)?;
    let path = work.path().canonicalize().map_err(Failure::encode)?;
    let mut command = Command::new(std::env::current_exe().map_err(Failure::encode)?);
    command
        .args(std::env::args_os().skip(1))
        .env(OWNER, std::process::id().to_string())
        .env(WORK, &path)
        .env("TMPDIR", &path);
    if let Some(stage) = &stage {
        command.env(STAGE, stage.as_os_str());
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
            unsafe {
                signal_hook_registry::register(signal, || {
                    INTERRUPTED.store(true, Ordering::Relaxed)
                })
            }
            .map_err(Failure::encode)?;
        }
        #[cfg(target_os = "linux")]
        if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } < 0 {
            return Err(Failure::encode(std::io::Error::last_os_error()));
        }
    }
    let before = memory();
    let mut child = command.spawn().map_err(Failure::encode)?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(Failure::encode)? {
            if matches!(status.code(), Some(0..=2)) {
                return Ok(Some(status));
            }
            stop_worker(&mut child);
            return Err(Failure::new("engine_failed", exit_cause(status, before, memory())));
        }
        if INTERRUPTED.load(Ordering::Relaxed) || started.elapsed() >= timeout {
            stop_worker(&mut child);
            return Err(Failure::new(
                "timeout",
                "Render interrupted or deadline expired.",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn exit_cause_names_memory_signal_and_status() {
        let killed = ExitStatus::from_raw(libc::SIGKILL);
        let limited = Memory { oom_kills: Some(3), limit: Some(764067840) };
        let message = exit_cause(killed, Memory { oom_kills: Some(2), ..limited }, limited);
        assert!(message.contains("out of memory") && message.contains("764067840 bytes (728.7 MiB)"), "{message}");
        let unlimited = Memory { oom_kills: Some(1), limit: None };
        let message = exit_cause(killed, Memory { oom_kills: Some(0), limit: None }, unlimited);
        assert!(message.contains("out of memory") && message.contains("signal 9"), "{message}");
        let message = exit_cause(killed, limited, limited);
        assert!(message.starts_with("The renderer ended by signal 9 (") && !message.contains("memory"), "{message}");
        let message = exit_cause(killed, Memory::default(), Memory::default());
        assert!(message.starts_with("The renderer ended by signal 9 ("), "{message}");
        let message = exit_cause(ExitStatus::from_raw(libc::SIGSEGV), limited, limited);
        assert!(message.starts_with(&format!("The renderer ended by signal {} (", libc::SIGSEGV)), "{message}");
        assert_eq!(exit_cause(ExitStatus::from_raw(101 << 8), limited, limited), "The renderer exited with status 101.");
    }
}
