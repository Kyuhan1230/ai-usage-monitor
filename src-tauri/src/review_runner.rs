//! One explicit, read-only Codex CLI request. No background inference, retries,
//! text from the webview, shell interpolation or prompt in the command line.
use crate::collector::{executable_command, hide_window, resolve_codex_command};
use crate::projects::review::Draft;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct ReviewState {
    pub draft: Mutex<Option<Draft>>,
    running: Mutex<()>,
}

#[cfg(windows)]
fn confirm() -> bool {
    use windows::{
        Win32::UI::WindowsAndMessaging::{
            IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW,
        },
        core::w,
    };
    unsafe {
        MessageBoxW(
            None,
            w!(
                "미리 본 사용량 집계와 분석 요청을 승인된 Codex CLI로 보낼까요?\n계정 사용량이 차감될 수 있습니다.\n\nSend the previewed metrics to Codex once? This can use your account quota."
            ),
            w!("Codex · 토큰 분석"),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}
#[cfg(not(windows))]
fn confirm() -> bool {
    false
}

impl ReviewState {
    pub fn run(&self, id: u64) -> Result<String, String> {
        let _guard = self.running.try_lock().map_err(|_| "busy")?;
        let hidden = crate::hidden_providers();
        if !self
            .draft
            .lock()
            .map_err(|_| "expired")?
            .as_ref()
            .is_some_and(|draft| draft.matches(id, &hidden))
        {
            return Err("expired".into());
        }
        if !confirm() {
            // Consume only this draft, never a replacement made while waiting.
            let mut draft = self.draft.lock().map_err(|_| "expired")?;
            let _ = Draft::take(&mut draft, id, &hidden);
            return Err("cancelled".into());
        }
        // Confirmation can stay open indefinitely. Recheck the trusted binary,
        // provider visibility and the exact single-use preview after that wait.
        let cli = resolve_codex_command().ok_or("approval")?;
        if crate::hidden_providers() != hidden {
            return Err("expired".into());
        }
        let prompt = Draft::take(&mut *self.draft.lock().map_err(|_| "expired")?, id, &hidden)?;
        let mut cmd = executable_command(&cli);
        let scratch = std::env::temp_dir().join(format!(
            "usage-review-{}-{}",
            std::process::id(),
            crate::datetime::now_ms()
        ));
        std::fs::create_dir(&scratch).map_err(|_| "failed")?;
        cmd.current_dir(&scratch);
        configure(&mut cmd);
        let result = execute(cmd, prompt, Duration::from_secs(120));
        // Never remove anything created by a third party or recurse through a link.
        let _ = std::fs::remove_dir(&scratch);
        if crate::hidden_providers() != hidden {
            return Err("expired".into());
        }
        result
    }
}

fn configure(cmd: &mut Command) {
    cmd.args([
        "exec",
        "--ignore-user-config",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--color",
        "never",
    ]);
    for item in [
        "approval_policy=\"never\"",
        "features.shell_tool=false",
        "features.unified_exec=false",
        "features.apps=false",
        "features.plugins=false",
        "features.multi_agent=false",
        "features.memories=false",
        "web_search=\"disabled\"",
        "mcp_servers={}",
        "project_doc_max_bytes=0",
        "model_reasoning_effort=\"low\"",
    ] {
        cmd.args(["-c", item]);
    }
    cmd.arg("-");
}

const MAX_OUTPUT: u64 = 32 * 1024;
fn execute(mut cmd: Command, prompt: String, timeout: Duration) -> Result<String, String> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|_| "failed")?;
    let mut input = child.stdin.take().expect("piped stdin");
    let out = child.stdout.take().expect("piped stdout");
    let deadline = Instant::now() + timeout;
    let (send, recv) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let ok = out.take(MAX_OUTPUT + 1).read_to_end(&mut buf).is_ok();
        let _ = send.send((ok, buf));
    });
    let (sent, done) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = sent.send(input.write_all(prompt.as_bytes()).is_ok());
    });
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err("failed".into()),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timeout".into());
            }
        }
    }
    let remaining = || deadline.saturating_duration_since(Instant::now());
    if !done.recv_timeout(remaining()).unwrap_or(false) {
        return Err("failed".into());
    }
    let (ok, bytes) = recv.recv_timeout(remaining()).map_err(|_| "timeout")?;
    if !ok || bytes.len() > MAX_OUTPUT as usize {
        return Err("failed".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "failed")?;
    let text = text.trim();
    if text.is_empty() {
        return Err("failed".into());
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_invocation_no_untrusted_args() {
        let mut c = Command::new("codex.exe");
        configure(&mut c);
        let args = c
            .get_args()
            .map(|a| a.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(args[0], "exec");
        for arg in [
            "--ephemeral",
            "read-only",
            "--ignore-user-config",
            "features.shell_tool=false",
            "features.apps=false",
            "web_search=\"disabled\"",
            "mcp_servers={}",
        ] {
            assert!(args.contains(&arg))
        }
        assert_eq!(args.last(), Some(&"-"));
    }
    #[test]
    fn process_transport_uses_stdin_and_bounds_wait() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "review_runner::tests::stub", "--nocapture"])
            .env("USAGE_REVIEW_FIXTURE", "answer");
        assert!(
            execute(cmd, "fixture request".into(), Duration::from_secs(10))
                .unwrap()
                .contains("fixture response")
        );
        let mut slow = Command::new(std::env::current_exe().unwrap());
        slow.args(["--exact", "review_runner::tests::stub", "--nocapture"])
            .env("USAGE_REVIEW_FIXTURE", "slow");
        assert_eq!(
            execute(slow, "".into(), Duration::from_millis(200)).unwrap_err(),
            "timeout"
        );
    }
    #[test]
    fn stub() {
        match std::env::var("USAGE_REVIEW_FIXTURE").as_deref() {
            Ok("answer") => {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).unwrap();
                assert_eq!(s, "fixture request");
                println!("fixture response");
            }
            Ok("slow") => std::thread::sleep(Duration::from_secs(5)),
            _ => {}
        }
    }
}
