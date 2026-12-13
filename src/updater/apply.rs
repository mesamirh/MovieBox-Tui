use std::path::{Path, PathBuf};
use std::process::Command;

const STAGED_BINARY_FILENAME: &str = ".moviebox_update_staged.exe";
const HELPER_SCRIPT_FILENAME: &str = "moviebox_update_helper.bat";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfUpdateOutcome {
    Success,
    RequiresManualUpgrade(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallationEnvironment {
    DirectReplace,
    Homebrew,
    Scoop,
    Termux,
    ReadOnly,
    WindowsHelper,
}

impl InstallationEnvironment {
    pub fn upgrade_instruction(&self) -> Option<&'static str> {
        match self {
            Self::Homebrew => {
                Some("This installation is managed by Homebrew. Run: brew upgrade moviebox-tui")
            }
            Self::Scoop => {
                Some("This installation is managed by Scoop. Run: scoop update moviebox-tui")
            }
            Self::Termux => Some(
                "Android / Termux update: run 'curl -fsSL https://github.com/mesamirh/MovieBox-Tui/releases/latest/download/install.sh | bash'",
            ),
            Self::ReadOnly => {
                Some("Binary directory is not user-writable. Update via system package manager.")
            }
            Self::DirectReplace | Self::WindowsHelper => None,
        }
    }

    pub fn has_managed_notice(&self) -> bool {
        self.upgrade_instruction().is_some()
    }
}

pub fn detect_environment(exe_path: &Path) -> InstallationEnvironment {
    if super::artifact::is_termux_environment() {
        return InstallationEnvironment::Termux;
    }

    if is_homebrew_managed(exe_path) {
        return InstallationEnvironment::Homebrew;
    }
    if is_scoop_managed(exe_path) {
        return InstallationEnvironment::Scoop;
    }
    if !is_writable(exe_path) {
        return InstallationEnvironment::ReadOnly;
    }
    if cfg!(windows) {
        return InstallationEnvironment::WindowsHelper;
    }

    InstallationEnvironment::DirectReplace
}

pub fn is_homebrew_managed(exe_path: &Path) -> bool {
    let check_path = |p: &Path| -> bool {
        let s = p.to_string_lossy();
        s.contains("/Cellar/")
            || s.contains("/opt/homebrew/")
            || s.contains("/usr/local/Cellar/")
            || s.contains("/home/linuxbrew/.linuxbrew/Cellar/")
    };

    if check_path(exe_path) {
        return true;
    }

    if let Ok(canonical) = exe_path.canonicalize() {
        if check_path(&canonical) {
            return true;
        }
    }

    false
}

pub fn is_scoop_managed(exe_path: &Path) -> bool {
    let check_path = |p: &Path| -> bool {
        let s = p.to_string_lossy().to_lowercase().replace('\\', "/");
        s.contains("/scoop/apps/") || s.contains("/scoop/shims/")
    };

    if check_path(exe_path) {
        return true;
    }

    if let Ok(canonical) = exe_path.canonicalize() {
        if check_path(&canonical) {
            return true;
        }
    }

    false
}

pub fn is_writable(exe_path: &Path) -> bool {
    let parent = match exe_path.parent() {
        Some(p) => p,
        None => return false,
    };

    let test_file = parent.join(format!(".moviebox_write_test_{}", std::process::id()));
    match std::fs::File::create(&test_file) {
        Ok(_) => {
            let _ = std::fs::remove_file(test_file);
            true
        }
        Err(_) => false,
    }
}

pub fn apply_staged_binary(
    staged_path: &Path,
    current_exe: &Path,
) -> Result<SelfUpdateOutcome, String> {
    apply_staged_binary_with_relaunch(staged_path, current_exe, true)
}

pub fn apply_staged_binary_with_relaunch(
    staged_path: &Path,
    current_exe: &Path,
    relaunch: bool,
) -> Result<SelfUpdateOutcome, String> {
    let env = detect_environment(current_exe);

    if let Some(instruction) = env.upgrade_instruction() {
        return Ok(SelfUpdateOutcome::RequiresManualUpgrade(
            instruction.to_string(),
        ));
    }

    match env {
        InstallationEnvironment::DirectReplace => {
            replace_binary_with_backup(staged_path, current_exe)?;
            Ok(SelfUpdateOutcome::Success)
        }
        InstallationEnvironment::WindowsHelper => {
            let result = spawn_windows_helper(staged_path, current_exe, relaunch);
            if result.is_err() {
                let _ = std::fs::remove_file(staged_path);
            }
            result.map(|_| SelfUpdateOutcome::Success)
        }
        _ => unreachable!(),
    }
}

pub fn persistent_staging_path(current_exe: &Path) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    current_exe.with_file_name(format!(
        ".moviebox_update_staged_{}_{nanos}_{n}",
        std::process::id()
    ))
}

pub fn stale_update_artifacts(current_exe: &Path) -> Vec<PathBuf> {
    let appended_old = PathBuf::from(format!("{}.old", current_exe.display()));
    vec![
        current_exe.with_file_name(STAGED_BINARY_FILENAME),
        current_exe.with_file_name(HELPER_SCRIPT_FILENAME),
        current_exe.with_extension("old"),
        appended_old,
        current_exe.with_file_name("moviebox_update_failed.txt"),
    ]
}

pub fn cleanup_stale_update_artifacts(current_exe: &Path) {
    for path in stale_update_artifacts(current_exe) {
        let _ = std::fs::remove_file(path);
    }
    if let Some(parent) = current_exe.parent()
        && let Ok(entries) = std::fs::read_dir(parent)
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name
                .to_string_lossy()
                .starts_with(".moviebox_update_staged")
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn sync_parent_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent()
        && let Ok(dir) = std::fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
}

fn set_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)
            .map_err(|e| format!("staged binary metadata error: {e}"))?
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms)
            .map_err(|e| format!("failed to set executable permissions: {e}"))?;
    }
    Ok(())
}

fn replace_binary_with_backup(staged_path: &Path, current_exe: &Path) -> Result<(), String> {
    use std::io::Write as _;
    {
        let mut staged = std::fs::OpenOptions::new()
            .write(true)
            .open(staged_path)
            .map_err(|e| format!("failed to open staged binary: {e}"))?;
        staged
            .flush()
            .map_err(|e| format!("failed to flush staged binary: {e}"))?;
        staged
            .sync_all()
            .map_err(|e| format!("failed to sync staged binary: {e}"))?;
    }

    set_executable(staged_path)?;

    let backup_path = current_exe.with_extension("old");
    let _ = std::fs::remove_file(&backup_path);
    if std::fs::hard_link(current_exe, &backup_path).is_err()
        && let Err(copy_err) = std::fs::copy(current_exe, &backup_path)
    {
        return Err(format!("failed to backup existing binary: {copy_err}"));
    }

    match std::fs::rename(staged_path, current_exe) {
        Ok(()) => Ok(()),
        Err(_) => {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default();
            let tmp = current_exe.with_extension(format!("new-{}-{nanos}", std::process::id()));
            let copied = std::fs::copy(staged_path, &tmp)
                .and_then(|_| {
                    let mut f = std::fs::OpenOptions::new().write(true).open(&tmp)?;
                    f.flush()?;
                    f.sync_all()?;
                    Ok(())
                })
                .and_then(|()| {
                    std::fs::rename(&tmp, current_exe).inspect_err(|_| {
                        let _ = std::fs::remove_file(&tmp);
                    })
                });
            match copied {
                Ok(()) => {
                    let _ = std::fs::remove_file(staged_path);
                    Ok(())
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    Err(format!(
                        "failed to replace binary: {e} (previous version kept at {})",
                        backup_path.display()
                    ))
                }
            }
        }
    }?;

    if let Err(e) = set_executable(current_exe) {
        log::warn!("post-update chmod failed (binary already replaced): {e}");
    }
    sync_parent_dir(current_exe);
    Ok(())
}

pub fn wait_for_pid_lines(pid: u32) -> Vec<String> {
    [
        "@echo off".to_string(),
        "set /a waited=0".to_string(),
        ":wait_loop".to_string(),
        format!(
            "%SystemRoot%\\System32\\tasklist.exe /FI \"PID eq {pid}\" 2>NUL | %SystemRoot%\\System32\\find.exe \"{pid}\" >NUL"
        ),
        "if %ERRORLEVEL% == 0 (".to_string(),
        "    set /a waited+=1".to_string(),
        "    if %waited% GEQ 60 goto wait_done".to_string(),
        "    %SystemRoot%\\System32\\ping.exe -n 2 127.0.0.1 >NUL".to_string(),
        "    goto wait_loop".to_string(),
        ")".to_string(),
        ":wait_done".to_string(),
    ]
    .to_vec()
}

fn render_helper_script(pid: u32, relaunch: bool) -> String {
    let mut lines = wait_for_pid_lines(pid);
    lines.extend([
        "set /a attempts=0".to_string(),
        ":move_loop".to_string(),
        "move /y \"%MB_STAGED_PATH%\" \"%MB_TARGET_EXE%\" >NUL 2>&1".to_string(),
        "if %ERRORLEVEL% NEQ 0 (".to_string(),
        "    set /a attempts+=1".to_string(),
        "    if %attempts% LSS 10 (".to_string(),
        "        %SystemRoot%\\System32\\ping.exe -n 2 127.0.0.1 >NUL".to_string(),
        "        goto move_loop".to_string(),
        "    )".to_string(),
        "    echo update failed: move attempts exhausted > \"%~dp0moviebox_update_failed.txt\""
            .to_string(),
    ]);
    if relaunch {
        lines.push("    start \"\" \"%MB_TARGET_EXE%\"".to_string());
    }
    lines.extend([
        "    exit /b 1".to_string(),
        ")".to_string(),
        "if exist \"%MB_STAGED_PATH%\" del /f /q \"%MB_STAGED_PATH%\"".to_string(),
    ]);
    if relaunch {
        lines.push("start \"\" \"%MB_TARGET_EXE%\"".to_string());
    }
    lines.push("del \"%~f0\"".to_string());
    lines.join("\r\n")
}

fn spawn_windows_helper(
    staged_path: &Path,
    current_exe: &Path,
    relaunch: bool,
) -> Result<(), String> {
    let helper_path = current_exe.with_file_name(HELPER_SCRIPT_FILENAME);
    let pid = std::process::id();

    let script_content = render_helper_script(pid, relaunch);

    let _ = std::fs::remove_file(&helper_path);
    {
        use std::io::Write as _;
        let mut helper = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&helper_path)
            .map_err(|e| format!("failed to write Windows update helper: {e}"))?;
        helper
            .write_all(script_content.as_bytes())
            .map_err(|e| format!("failed to write Windows update helper: {e}"))?;
    }

    let mut cmd = Command::new("cmd.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.arg("/D").arg("/C");
        cmd.raw_arg(format!("\"{}\"", helper_path.display()));
        cmd.creation_flags(crate::player::CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(not(windows))]
    {
        cmd.args(["/D", "/C", &helper_path.to_string_lossy()]);
    }
    cmd.env("MB_STAGED_PATH", staged_path);
    cmd.env("MB_TARGET_EXE", current_exe);
    cmd.spawn()
        .map_err(|e| format!("failed to spawn Windows update helper: {e}"))?;

    Ok(())
}

pub fn resolve_executable_path(path: &Path) -> PathBuf {
    if path.exists() {
        return path.to_path_buf();
    }

    let raw = path.to_string_lossy();
    let without_deleted = raw.strip_suffix(" (deleted)").unwrap_or(&raw);
    let candidate = PathBuf::from(without_deleted);
    if candidate.exists() {
        return candidate;
    }

    if candidate.extension().and_then(|ext| ext.to_str()) == Some("old") {
        let stripped = candidate.with_extension("");
        if stripped.exists() {
            return stripped;
        }
    }

    if let Some(file_name) = candidate.file_name().and_then(|s| s.to_str()) {
        if let Some(base_name) = file_name.strip_suffix(".old") {
            let stripped = candidate.with_file_name(base_name);
            if stripped.exists() {
                return stripped;
            }
        }
    }

    path.to_path_buf()
}

pub fn restart_process(exe_path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let resolved = resolve_executable_path(exe_path);
        let args: Vec<String> = std::env::args().skip(1).collect();
        let err = Command::new(&resolved).args(&args).exec();
        Err(format!(
            "failed to exec restarted process {}: {err}",
            resolved.display()
        ))
    }

    #[cfg(windows)]
    {
        let _ = exe_path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_staging_path_lives_beside_executable() {
        let exe = Path::new("/opt/tools/moviebox-tui.exe");
        let staged = persistent_staging_path(exe);
        assert_eq!(staged.parent(), Some(Path::new("/opt/tools")));
        assert!(staged.to_string_lossy().contains("moviebox_update_staged"));
    }

    #[test]
    fn stale_artifacts_cover_staging_and_helper() {
        let exe = Path::new("C:/App/moviebox-tui.exe");
        let paths = stale_update_artifacts(exe);
        assert_eq!(paths.len(), 5);
        assert!(paths.iter().any(|p| p.ends_with("moviebox-tui.exe.old")));
        assert!(
            paths[0]
                .to_string_lossy()
                .contains("moviebox_update_staged")
        );
        assert!(
            paths[1]
                .to_string_lossy()
                .contains("moviebox_update_helper.bat")
        );
    }

    #[test]
    fn detects_scoop_managed_environment() {
        let win_path =
            Path::new("C:\\Users\\user\\scoop\\apps\\moviebox-tui\\0.1.23\\moviebox-tui.exe");
        assert!(is_scoop_managed(win_path));
        assert_eq!(detect_environment(win_path), InstallationEnvironment::Scoop);

        let shim_path = Path::new("C:\\Users\\user\\scoop\\shims\\moviebox-tui.exe");
        assert!(is_scoop_managed(shim_path));
        assert_eq!(
            detect_environment(shim_path),
            InstallationEnvironment::Scoop
        );
    }

    #[test]
    fn helper_script_waits_moves_and_cleans_up() {
        let script = render_helper_script(4242, true);
        let lines: Vec<&str> = script.split("\r\n").collect();
        assert_eq!(lines[0], "@echo off");
        assert!(script.contains(
            "%SystemRoot%\\System32\\tasklist.exe /FI \"PID eq 4242\" 2>NUL | %SystemRoot%\\System32\\find.exe \"4242\" >NUL"
        ));
        assert!(script.contains("move /y \"%MB_STAGED_PATH%\" \"%MB_TARGET_EXE%\" >NUL 2>&1"));
        assert!(script.contains(":move_loop"));
        assert!(script.contains("if %attempts% LSS 10 ("));
        assert!(script.contains("if exist \"%MB_STAGED_PATH%\" del /f /q \"%MB_STAGED_PATH%\""));
        assert!(script.contains("start \"\" \"%MB_TARGET_EXE%\""));
        assert!(script.contains("moviebox_update_failed.txt"));
        assert!(script.contains("exit /b 1"));
        assert!(script.contains("if %waited% GEQ 60 goto wait_done"));
        assert_eq!(*lines.last().expect("non-empty"), "del \"%~f0\"");
    }

    #[test]
    fn cleanup_removes_only_known_artifacts() {
        let dir = std::env::temp_dir().join(format!("mbx_apply_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("moviebox-tui.exe");
        std::fs::write(&exe, b"current").unwrap();
        let staged = persistent_staging_path(&exe);
        std::fs::write(&staged, b"staged").unwrap();
        cleanup_stale_update_artifacts(&exe);
        assert!(!staged.exists());
        assert!(exe.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_executable_path_handles_existing_and_deleted_suffixes() {
        let temp = tempfile::tempdir().unwrap();
        let real_exe = temp.path().join("moviebox-tui");
        std::fs::write(&real_exe, b"test-bin").unwrap();

        assert_eq!(resolve_executable_path(&real_exe), real_exe);

        let deleted_path = temp.path().join("moviebox-tui (deleted)");
        assert_eq!(resolve_executable_path(&deleted_path), real_exe);

        let old_deleted_path = temp.path().join("moviebox-tui.old (deleted)");
        assert_eq!(resolve_executable_path(&old_deleted_path), real_exe);

        let old_path = temp.path().join("moviebox-tui.old");
        assert_eq!(resolve_executable_path(&old_path), real_exe);
    }
}
