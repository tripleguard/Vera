use crate::backend::Job;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

// The CUDA 13.5 runtime archive alone is about 407 MiB.
pub(crate) const MAX_ZIP: u64 = 416 * 1024 * 1024;
const EXE: &str = "llama-server.exe";
const EXTRACT: &str = include_str!("extract_llama_runtime.ps1");

#[derive(Default, Deserialize, Serialize)]
struct Selection {
    current: Option<String>,
    previous: Option<String>,
}

pub(crate) fn digest_ok(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn selection(root: &Path) -> Result<Selection, String> {
    let file = match File::open(root.join("selection.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Selection::default()),
        Err(error) => return Err(crate::err(error)),
    };
    let value: Selection = serde_json::from_reader(file.take(4096)).map_err(crate::err)?;
    if value
        .current
        .iter()
        .chain(value.previous.iter())
        .all(|value| digest_ok(value))
    {
        Ok(value)
    } else {
        Err("Повреждён выбор версии llama-server".into())
    }
}

fn publish(root: &Path, value: &Selection) -> Result<(), String> {
    let file = root.join("selection.json");
    let mut temporary = tempfile::NamedTempFile::new_in(root).map_err(crate::err)?;
    serde_json::to_writer(temporary.as_file_mut(), value).map_err(crate::err)?;
    temporary.as_file().sync_all().map_err(crate::err)?;
    temporary.persist(file).map_err(crate::err)?;
    Ok(())
}

// Serialize selection changes with cleanup, including CLI installs and rollback.
fn lock_selection(root: &Path) -> Result<File, String> {
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(root.join("selection.lock"))
        .map_err(crate::err)?;
    file.try_lock()
        .map_err(|_| "Выполняется смена версии llama.cpp".to_owned())?;
    Ok(file)
}

pub(crate) fn prune(profile: &Path, running: &Path) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    let root = profile.join("llama-runtime");
    let versions = root.join("versions");
    if running.parent().and_then(Path::parent) != Some(versions.as_path()) {
        return Ok(());
    }
    let plain = |path: &Path| {
        fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.file_attributes() & 0x400 == 0)
    };
    if !plain(&root) || !plain(&versions) {
        return Ok(());
    }
    let _lock = lock_selection(&root)?;
    let mut selected = selection(&root)?;
    let Some(current) = selected.current.as_ref() else {
        return Ok(());
    };
    if versions.join(current).join(EXE) != running || !running.is_file() {
        return Ok(());
    }
    if selected.previous.take().is_some() {
        publish(&root, &selected)?;
    }
    for entry in fs::read_dir(&versions).map_err(crate::err)?.flatten() {
        let name = entry.file_name();
        let id = name.to_string_lossy();
        let path = entry.path();
        if !digest_ok(&id) || id.eq_ignore_ascii_case(current) || !plain(&path) {
            continue;
        }
        let Ok(files) = fs::read_dir(&path).and_then(|it| it.collect::<io::Result<Vec<_>>>())
        else {
            continue;
        };
        if !files.iter().all(|f| {
            f.file_type().is_ok_and(|t| t.is_file())
                && (f.file_name() == EXE
                    || f.path()
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("dll")))
        }) {
            continue;
        }
        // A server still in use by another process cannot be deleted on Windows.
        if let Err(e) = fs::remove_file(path.join(EXE)) {
            if e.kind() != io::ErrorKind::NotFound {
                continue;
            }
        }
        for file in files {
            if file.file_name() != EXE {
                let _ = fs::remove_file(file.path());
            }
        }
        let _ = fs::remove_dir(path);
    }
    Ok(())
}

pub fn executable(profile: &Path) -> Result<Option<PathBuf>, String> {
    let root = profile.join("llama-runtime");
    selection(&root)?
        .current
        .map(|version| {
            let exe = root.join("versions").join(version).join(EXE);
            if exe.is_file() {
                Ok(exe)
            } else {
                Err("Выбранная версия llama-server недоступна. Выполните откат".into())
            }
        })
        .transpose()
}

pub fn cuda_profile(profile: &Path) -> PathBuf {
    profile.join("cuda")
}

pub fn install(profile: &Path, archive: &Path, digest: &str) -> Result<(), String> {
    install_pair(profile, archive, digest, None)
}

fn verified_copy(archive: &Path, digest: &str, verified: &Path) -> Result<String, String> {
    if !digest_ok(digest) {
        return Err("Укажите полный SHA-256 архива llama.cpp".into());
    }
    let file = File::open(archive).map_err(crate::err)?;
    if file.metadata().map_err(crate::err)?.len() > MAX_ZIP {
        return Err(format!("Архив llama.cpp превышает {} МиБ", MAX_ZIP >> 20));
    }
    let mut output = File::create(verified).map_err(crate::err)?;
    let mut sha = Sha256::new();
    let mut input = file.take(MAX_ZIP + 1);
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0u64;
    loop {
        let length = input.read(&mut buffer).map_err(crate::err)?;
        if length == 0 {
            break;
        }
        sha.update(&buffer[..length]);
        output.write_all(&buffer[..length]).map_err(crate::err)?;
        size += length as u64;
    }
    let actual = sha
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if size > MAX_ZIP || !actual.eq_ignore_ascii_case(digest) {
        return Err("SHA-256 архива llama.cpp не совпадает".into());
    }
    Ok(actual)
}

pub fn install_pair(
    profile: &Path,
    archive: &Path,
    digest: &str,
    cuda: Option<(&Path, &str)>,
) -> Result<(), String> {
    let root = profile.join("llama-runtime");
    let versions = root.join("versions");
    fs::create_dir_all(&versions).map_err(crate::err)?;
    let _lock = lock_selection(&root)?;
    let mut selected = selection(&root)?;
    let stage = tempfile::tempdir_in(&versions).map_err(crate::err)?;
    let verified = stage.path().join("runtime.zip");
    let libs = stage.path().join("libraries.zip");
    let mut actual = verified_copy(archive, digest, &verified)?;
    if let Some((file, hash)) = cuda {
        let other = verified_copy(file, hash, &libs)?;
        actual = Sha256::digest(format!("{actual}{other}"))
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
    }
    if selected.current.as_deref() == Some(actual.as_str()) {
        return Ok(());
    }
    let target = versions.join(&actual);
    if !target.exists() {
        let payload = stage.path().join("bin");
        fs::create_dir(&payload).map_err(crate::err)?;
        extract(&verified, &payload)?;
        if cuda.is_some() {
            extract(&libs, &payload)?;
        }
        validate(&payload, cuda.is_some())?;
        fs::rename(&payload, &target).map_err(crate::err)?;
    } else {
        validate(&target, cuda.is_some())?;
    }
    selected.previous = selected.current.replace(actual);
    publish(&root, &selected)
}

fn validate(dir: &Path, cuda: bool) -> Result<(), String> {
    let exe = dir.join(EXE);
    probe(&exe)?;
    if cuda
        && (!dir.join("ggml-cuda.dll").is_file()
            || !devices(&exe, Duration::from_secs(20)).is_some_and(|s| has_device(&s, "CUDA")))
    {
        return Err(
            "llama.cpp не обнаружил совместимую видеокарту CUDA. Проверьте драйвер NVIDIA.".into(),
        );
    }
    Ok(())
}

pub fn has_device(list: &str, kind: &str) -> bool {
    list.lines().any(|line| {
        line.trim()
            .strip_prefix(kind)
            .and_then(|tail| tail.split_once(':'))
            .is_some_and(|(index, name)| {
                !index.is_empty()
                    && index.bytes().all(|b| b.is_ascii_digit())
                    && !name.trim().is_empty()
            })
    })
}

#[test]
fn gpu_probe_requires_an_enumerated_adapter() {
    for name in ["AMD Radeon", "Intel Arc", "NVIDIA GeForce"] {
        let listing = format!("Available devices:\n  Vulkan1: {name} (4096 MiB)");
        assert!(has_device(&listing, "Vulkan"));
        assert!(!has_device(&listing, "CUDA"));
    }
    assert!(has_device("  CUDA0: NVIDIA GeForce", "CUDA"));
    assert!(!has_device("CUDA error: unavailable\nVulkan0:", "CUDA"));
}

fn output(mut command: Command, timeout: Duration) -> Option<String> {
    let mut file = tempfile::tempfile().ok()?;
    command.stdout(file.try_clone().ok()?).stderr(Stdio::null());
    run_probe(command, timeout, "Проверка устройств").ok()?;
    file.rewind().ok()?;
    let mut text = String::new();
    file.take(8192).read_to_string(&mut text).ok()?;
    Some(text)
}

pub fn devices(exe: &Path, timeout: Duration) -> Option<String> {
    let mut command = llama_command(exe);
    command.current_dir(exe.parent()?).arg("--list-devices");
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("LLAMA_ARG_")
        {
            command.env_remove(name);
        }
    }
    output(command, timeout)
}

pub fn cuda_version() -> Option<(u32, u32)> {
    let exe = PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/nvidia-smi.exe");
    if !exe.is_file() {
        return None;
    }
    let mut cmd = Command::new(exe);
    cmd.arg("--version");
    let info = output(cmd, Duration::from_secs(5))?;
    info.lines().find_map(|line| {
        let (key, version) = line.split_once(':')?;
        if !matches!(key.trim(), "CUDA version" | "CUDA UMD version") {
            return None;
        }
        let (major, minor) = version.trim().split_once('.')?;
        Some((major.parse().ok()?, minor.parse().ok()?))
    })
}

pub fn rollback(profile: &Path) -> Result<(), String> {
    let root = profile.join("llama-runtime");
    let _lock = lock_selection(&root)?;
    let mut selected = selection(&root)?;
    if selected.current.is_none() && selected.previous.is_none() {
        return Err("Нет предыдущей версии llama-server".into());
    }
    if let Some(version) = &selected.previous {
        probe(&root.join("versions").join(version).join(EXE))?;
    }
    std::mem::swap(&mut selected.current, &mut selected.previous);
    publish(&root, &selected)
}

fn extract(archive: &Path, directory: &Path) -> Result<(), String> {
    let windows = std::env::var_os("SystemRoot").ok_or("Не найден каталог Windows")?;
    let powershell = PathBuf::from(windows).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut command = Command::new(powershell);
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            EXTRACT,
        ])
        .env("VERA_RUNTIME_ARCHIVE", archive)
        .env("VERA_RUNTIME_PAYLOAD", directory)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    run_probe(command, Duration::from_secs(60), "Распаковка ZIP llama.cpp")?;
    if directory.join(EXE).is_file() {
        Ok(())
    } else {
        Err("В ZIP отсутствует llama-server.exe".into())
    }
}

pub(crate) fn llama_command(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    if let Ok(install) = crate::backend::Launch::detect() {
        let directory = if install.packaged {
            install.root.join("msvc")
        } else {
            install.root.join("build/msvc-runtime")
        };
        if directory.is_dir() {
            let current = std::env::var_os("PATH").unwrap_or_default();
            if let Ok(path) = std::env::join_paths(
                std::iter::once(directory).chain(std::env::split_paths(&current)),
            ) {
                command.env("PATH", path);
            }
        }
    }
    command
}

fn probe(exe: &Path) -> Result<(), String> {
    let mut command = llama_command(exe);
    command
        .current_dir(exe.parent().unwrap())
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    run_probe(
        command,
        Duration::from_secs(10),
        "Проверка версии llama-server",
    )
}

pub(crate) fn build_number(exe: &Path) -> Option<u32> {
    let mut output = tempfile::tempfile().ok()?;
    let mut command = llama_command(exe);
    command
        .current_dir(exe.parent()?)
        .arg("--version")
        .stdout(output.try_clone().ok()?)
        .stderr(output.try_clone().ok()?);
    run_probe(
        command,
        Duration::from_secs(10),
        "Проверка версии llama-server",
    )
    .ok()?;
    output.rewind().ok()?;
    let mut text = String::new();
    output.take(8192).read_to_string(&mut text).ok()?;
    parse_build_number(&text)
}

fn parse_build_number(text: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        let version = line.trim().strip_prefix("version:")?.trim_start();
        if let Some((_, build)) = version.split_once("(build ") {
            return build.split([',', ')']).next()?.trim().parse().ok();
        }
        version
            .split_whitespace()
            .next()?
            .trim_start_matches('b')
            .parse()
            .ok()
    })
}

pub(crate) fn run_probe(
    mut command: Command,
    timeout: Duration,
    label: &str,
) -> Result<(), String> {
    let job = Job::new().map_err(crate::err)?;
    let mut child = command
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("{label}: {error}"))?;
    let result = if let Err(error) = job.assign(&child) {
        if matches!(child.try_wait(), Ok(Some(status)) if status.success()) {
            Ok(())
        } else {
            Err(format!("{label}: {error}"))
        }
    } else {
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break Ok(()),
                Ok(Some(status)) => break Err(format!("{label}: код {status}")),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Ok(None) => break Err(format!("{label}: превышено время ожидания")),
                Err(error) => break Err(crate::err(error)),
            }
        }
    };
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}
