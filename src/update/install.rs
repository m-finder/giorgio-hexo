use anyhow::{Context, Result, ensure};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn run(command: &mut Command) -> Result<()> {
    let output = command.stdin(Stdio::null()).output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

pub(super) fn install(archive: &Path, version: &str) -> Result<PathBuf> {
    let exe = env::current_exe()?;
    install_at(archive, version, &exe)
}

#[derive(Debug)]
pub(super) struct ManualInstall(&'static str);

impl std::fmt::Display for ManualInstall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for ManualInstall {}

fn staging_dir(target: &Path) -> Result<tempfile::TempDir> {
    tempfile::tempdir_in(target.parent().context("找不到安装目录")?)
        .context(ManualInstall("无法写入应用所在目录"))
}

#[cfg(target_os = "macos")]
fn install_at(archive: &Path, version: &str, exe: &Path) -> Result<PathBuf> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    let app = exe
        .ancestors()
        .nth(3)
        .filter(|p| {
            p.extension().is_some_and(|e| e == "app")
                && exe.ends_with("Contents/MacOS/giorgio-hexo")
        })
        .context(ManualInstall("请打开安装包，将应用拖入“应用程序”文件夹"))?;
    let stage = staging_dir(app)?;
    let next = stage.path().join("Giorgio Hexo.app");
    let mount = tempfile::tempdir()?;
    run(Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-readonly",
            "-nobrowse",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(mount.path())
        .arg(archive))
    .context("无法挂载安装包")?;
    let copy = run(Command::new("/usr/bin/ditto")
        .arg(mount.path().join("Giorgio Hexo.app"))
        .arg(&next));
    let detach = run(Command::new("/usr/bin/hdiutil")
        .arg("detach")
        .arg(mount.path()));
    copy.context("无法复制应用")?;
    detach.context("无法卸载安装包")?;
    run(Command::new("/usr/bin/codesign")
        .args([
            "--verify",
            "--deep",
            "--strict",
            "-R=identifier \"app.giorgio.hexo\"",
        ])
        .arg(&next))
    .context("应用签名验证失败")?;
    let info = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleShortVersionString", "raw"])
        .arg(next.join("Contents/Info.plist"))
        .output()?;
    ensure!(
        info.status.success()
            && String::from_utf8_lossy(&info.stdout).trim() == version
            && next.join("Contents/MacOS/giorgio-hexo").is_file(),
        "安装包版本或内容不匹配"
    );
    let from = CString::new(next.as_os_str().as_bytes())?;
    let to = CString::new(app.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(std::io::Error::last_os_error()).context(ManualInstall("无法替换应用"));
    }
    Ok(app.to_path_buf())
}

#[cfg(any(test, windows, target_os = "linux"))]
fn extract_executable(archive: &Path, dir: &Path, name: &str, magic: &[u8]) -> Result<PathBuf> {
    use std::{fs, io::Read};

    #[cfg(windows)]
    let mut tar = {
        use std::os::windows::process::CommandExt;
        let system = PathBuf::from(env::var_os("SystemRoot").context("找不到系统目录")?);
        let mut tar = Command::new(system.join("System32/tar.exe"));
        tar.creation_flags(0x0800_0000);
        tar
    };
    #[cfg(unix)]
    let mut tar = Command::new(if Path::new("/usr/bin/tar").exists() {
        "/usr/bin/tar"
    } else {
        "/bin/tar"
    });
    ensure!(
        Path::new(tar.get_program()).is_file(),
        ManualInstall("找不到系统解压工具")
    );
    let next = dir.join(name);
    run(tar
        .env_remove("TAR_OPTIONS")
        .arg("-xOf")
        .arg(archive)
        .arg(name)
        .stdout(fs::File::create_new(&next)?))
    .context("无法解压安装包")?;
    let mut header = [0; 4];
    fs::File::open(&next)?.read_exact(&mut header)?;
    ensure!(header.starts_with(magic), "安装包内容无效");
    Ok(next)
}

#[cfg(any(windows, target_os = "linux"))]
fn install_at(archive: &Path, _version: &str, exe: &Path) -> Result<PathBuf> {
    use std::fs;

    let stage = staging_dir(exe)?;
    #[cfg(target_os = "linux")]
    {
        let next = extract_executable(archive, stage.path(), "giorgio-hexo", b"\x7fELF")?;
        fs::set_permissions(&next, fs::metadata(exe)?.permissions())?;
        fs::rename(&next, exe).context(ManualInstall("无法替换应用"))?;
    }
    #[cfg(windows)]
    {
        let next = extract_executable(archive, stage.path(), "giorgio-hexo.exe", b"MZ")?;
        let backup = stage.path().join("previous.exe");
        fs::rename(exe, &backup).context(ManualInstall("无法备份原程序"))?;
        if let Err(error) = fs::rename(&next, exe) {
            if fs::rename(&backup, exe).is_err() {
                let _ = stage.keep();
                anyhow::bail!("原程序已备份到 {}", backup.display());
            }
            return Err(error).context(ManualInstall("无法替换应用"));
        }
        if fs::remove_file(&backup).is_err() {
            let _ = self_replace::self_delete_at(&backup);
        }
    }
    Ok(exe.to_owned())
}

#[test]
fn extract_only_the_expected_executable_and_reject_invalid_content() -> Result<()> {
    use std::fs;

    let root = tempfile::tempdir()?;
    fs::write(root.path().join("other"), "ignored")?;
    for (archive, name, magic) in [
        ("linux.tar.gz", "giorgio-hexo", &b"\x7fELF"[..]),
        ("windows.zip", "giorgio-hexo.exe", &b"MZ"[..]),
    ] {
        if cfg!(target_os = "linux") && archive.ends_with(".zip") {
            continue;
        }
        let data = [magic, b"dummy data"].concat();
        fs::write(root.path().join(name), &data)?;
        run(Command::new("tar")
            .current_dir(root.path())
            .args(["-acf", archive, name, "other"]))?;
        let archive = root.path().join(archive);
        let stage = tempfile::tempdir()?;
        let path = extract_executable(&archive, stage.path(), name, magic)?;
        assert_eq!(fs::read(path)?, data);
        assert!(!stage.path().join("other").exists());
        let invalid = tempfile::tempdir()?;
        assert!(extract_executable(&archive, invalid.path(), name, b"bad").is_err());
        #[cfg(any(windows, target_os = "linux"))]
        if cfg!(windows) == name.ends_with(".exe") {
            let exe = root.path().join("original");
            fs::write(&exe, "old")?;
            assert_eq!(install_at(&archive, "1.0.0", &exe)?, exe);
            assert_eq!(fs::read(&exe)?, data);
        }
    }
    Ok(())
}

#[test]
#[ignore]
fn install_latest_release_in_temporary_directory() -> Result<()> {
    let release = super::check("0.0.0")?.context("没有可测试的版本")?;
    let download = release.download("0.0.0", |_| {})?;
    let archive = download.path().join(&release.asset.name);
    let root = tempfile::tempdir()?;
    let exe = root.path().join(if cfg!(target_os = "macos") {
        "临时测试.app/Contents/MacOS/giorgio-hexo"
    } else if cfg!(windows) {
        "临时测试.exe"
    } else {
        "临时测试"
    });
    std::fs::create_dir_all(exe.parent().unwrap())?;
    std::fs::write(&exe, b"old")?;
    let installed = install_at(&archive, release.version(), &exe)?;
    assert!(installed.starts_with(root.path()));
    assert!(exe.metadata()?.len() > 1024 * 1024);
    Ok(())
}
