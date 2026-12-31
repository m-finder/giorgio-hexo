use crate::blog::{Blog, Entry, Section, front_matter};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{Read, Seek},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn hidden_command(name: &str) -> Command {
    let mut cmd = Command::new(name);
    cmd.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn command(root: &Path, name: &str) -> Command {
    #[cfg(windows)]
    let name = if name == "npm" { "npm.cmd" } else { name };
    let mut cmd = hidden_command(name);
    let mut paths: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    paths.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    if let Some(home) = env::var_os("HOME") {
        let nvm = PathBuf::from(home).join(".nvm/versions/node");
        let mut versions: Vec<_> = fs::read_dir(nvm)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        versions.sort_by_cached_key(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .trim_start_matches('v')
                .split('.')
                .map(|part| part.parse::<u32>().unwrap_or(0))
                .collect::<Vec<_>>()
        });
        paths.extend(versions.into_iter().rev().map(|p| p.join("bin")));
    }
    if let Ok(path) = env::join_paths(paths) {
        cmd.env("PATH", path);
    }
    cmd.current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("NO_COLOR", "1");
    cmd
}

fn message(log: &str) -> String {
    let lines: Vec<_> = log.lines().filter(|s| !s.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(8)..]
        .join("\n")
        .chars()
        .take(1200)
        .collect()
}

fn run(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .output()
        .with_context(|| format!("无法执行 {}", cmd.get_program().to_string_lossy()))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("{}", message(&format!("{stdout}\n{stderr}")));
    }
    if out.stdout.ends_with(&[0]) {
        return String::from_utf8(out.stdout).context("Git 文件路径不是 UTF-8");
    }
    Ok(stdout.trim().to_owned())
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String> {
    run(command(root, "git").arg("--literal-pathspecs").args(args))
}

pub fn branch(root: &Path) -> Result<String> {
    ensure!(
        root.join(".git").exists()
            && Path::new(&git(root, &["rev-parse", "--show-toplevel"])?).canonicalize()? == root,
        "博客目录不是独立的 Git 仓库"
    );
    let branch = git(root, &["branch", "--show-current"])?;
    ensure!(!branch.is_empty(), "请先切换到 Git 分支");
    Ok(branch)
}

pub fn head_content(root: &Path, path: &Path) -> Option<String> {
    if !root.join(".git").exists() {
        return None;
    }
    let relative = path.strip_prefix(root).ok()?;
    let tree = command(root, "git")
        .args(["--literal-pathspecs", "ls-tree", "-z", "HEAD", "--"])
        .arg(relative)
        .output()
        .ok()?;
    if !tree.status.success() {
        let head = command(root, "git")
            .args(["rev-parse", "--verify", "--quiet", "HEAD"])
            .output()
            .ok()?;
        return (head.status.code() == Some(1)).then(String::new);
    }
    if tree.stdout.is_empty() {
        return Some(String::new());
    }
    let entry = String::from_utf8(tree.stdout).ok()?;
    let object = entry.split_once('\t')?.0.split_whitespace().nth(2)?;
    let content = command(root, "git")
        .args(["cat-file", "blob", object])
        .output()
        .ok()?;
    if !content.status.success() {
        return None;
    }
    Some(
        String::from_utf8(content.stdout)
            .ok()?
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n"),
    )
}

pub fn pull(root: &Path) -> Result<()> {
    pull_with_timeout(root, Duration::from_secs(30))
}

pub(crate) fn pull_with_timeout(root: &Path, timeout: Duration) -> Result<()> {
    branch(root)?;
    let mut log = tempfile::tempfile()?;
    let mut cmd = command(root, "git");
    cmd.args([
        "--literal-pathspecs",
        "pull",
        "--ff-only",
        "--no-rebase",
        "--no-autostash",
    ])
    .stdout(log.try_clone()?)
    .stderr(log.try_clone()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().context("无法执行 Git 拉取")?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout => {
                thread::sleep(Duration::from_millis(50));
            }
            result => {
                stop_pull(&mut child);
                result.context("无法读取 Git 拉取状态")?;
                bail!("拉取更新超时，请检查网络或 Git 认证后重试");
            }
        }
    };
    if !status.success() {
        log.rewind()?;
        let mut output = Vec::new();
        log.read_to_end(&mut output)?;
        bail!("{}", message(&String::from_utf8_lossy(&output)));
    }
    Ok(())
}

fn stop_pull(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(windows)]
    let _ = hidden_command("taskkill")
        .args(["/PID", &child.id().to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

fn upstream(root: &Path) -> Result<(String, String)> {
    let name = branch(root)?;
    let remote = git(root, &["config", "--get", &format!("branch.{name}.remote")])
        .context("当前分支未关联远程仓库")?;
    let target = git(root, &["config", "--get", &format!("branch.{name}.merge")])?;
    ensure!(
        remote != "." && target.starts_with("refs/heads/"),
        "未找到远程分支"
    );
    Ok((remote, target))
}

pub struct PushFile {
    pub path: PathBuf,
    pub status: &'static str,
    pub selected: bool,
}

pub struct PushPlan {
    pub files: Vec<PushFile>,
    pub ahead: usize,
    upstream: (String, String),
    head: String,
}

impl PushPlan {
    pub fn load(blog: &Blog, current: &Entry) -> Result<Self> {
        blog.check_config()?;
        let root = &blog.root;
        let upstream = upstream(root)?;
        let status = git(
            root,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--ahead-behind",
                "--no-renames",
                "--untracked-files=all",
            ],
        )?;
        let mut changes = BTreeMap::new();
        let mut ahead = 0;
        let mut head = String::new();
        for record in status.split_terminator('\0') {
            if let Some(oid) = record.strip_prefix("# branch.oid ") {
                head = oid.to_owned();
            } else if let Some(counts) = record.strip_prefix("# branch.ab +") {
                ahead = counts
                    .split_once(' ')
                    .context("无法读取提交数量")?
                    .0
                    .parse()?;
            } else if let Some(path) = record.strip_prefix("? ") {
                if !path.ends_with('/') {
                    changes.insert(PathBuf::from(path), "新增");
                }
            } else if let Some(tracked) = record.strip_prefix("1 ") {
                let mut fields = tracked.splitn(8, ' ');
                let flags = fields.next().unwrap();
                let path = fields.nth(6).context("无法读取 Git 文件路径")?;
                let label = if flags.contains('D') {
                    "删除"
                } else if flags.contains('A') {
                    "新增"
                } else {
                    "修改"
                };
                changes.insert(PathBuf::from(path), label);
            } else if record.starts_with("u ") {
                bail!("请先解决 Git 合并冲突");
            }
        }
        let current_path = current.path.strip_prefix(root)?;
        if current.section == Section::Drafts {
            changes.insert(current_path.to_owned(), "发布草稿");
            let tracked = run(command(root, "git")
                .args(["--literal-pathspecs", "ls-files", "-z", "--"])
                .arg(current.path.with_extension("")))?;
            for path in tracked.split_terminator('\0') {
                changes.entry(PathBuf::from(path)).or_insert("随草稿移动");
            }
        }
        let mut files: Vec<_> = changes
            .into_iter()
            .map(|(path, status)| PushFile {
                selected: path == current_path,
                path,
                status,
            })
            .collect();
        files.sort_by_key(|file| !file.selected);
        Ok(Self {
            files,
            ahead,
            upstream,
            head,
        })
    }

    pub fn selected_count(&self) -> usize {
        self.files.iter().filter(|file| file.selected).count()
    }

    pub fn can_push(&self) -> bool {
        self.ahead > 0 || self.files.iter().any(|file| file.selected)
    }
}

pub fn push(blog: &Blog, mut current: Entry, plan: PushPlan) -> Result<PathBuf> {
    ensure!(plan.can_push(), "请选择要推送的文件");
    let root = &blog.root;
    ensure!(
        upstream(root)? == plan.upstream && git(root, &["rev-parse", "HEAD"])? == plan.head,
        "分支或提交已变化，请重新选择文件"
    );
    let (remote, target) = plan.upstream;
    let mut paths: BTreeSet<_> = plan
        .files
        .into_iter()
        .filter(|f| f.selected)
        .map(|f| root.join(f.path))
        .collect();
    if !paths.is_empty() {
        for entry in &blog.files {
            if paths.contains(&entry.path) && entry.path.is_file() {
                check_publish(entry)?;
            }
        }
        let title = if paths.len() == 1 && paths.contains(&current.path) {
            current.title.clone()
        } else {
            format!("{} 个文件", paths.len())
        };
        if current.section == Section::Drafts && paths.contains(&current.path) {
            let draft = &current.path;
            let assets = draft.with_extension("");
            let tracked = run(command(root, "git")
                .args(["--literal-pathspecs", "ls-files", "-z", "--"])
                .arg(draft)
                .arg(&assets))?;
            let tracked: BTreeSet<_> = tracked
                .split_terminator('\0')
                .map(|s| root.join(s))
                .collect();
            let dest = blog.promote(draft)?;
            let mut moved = BTreeSet::new();
            for path in paths {
                if path == *draft {
                    moved.insert(dest.clone());
                } else if let Ok(name) = path.strip_prefix(&assets) {
                    let new = dest.with_extension("").join(name);
                    if new.exists() {
                        moved.insert(new);
                    }
                } else {
                    moved.insert(path);
                    continue;
                }
                if tracked.contains(&path) {
                    moved.insert(path);
                }
            }
            paths = moved;
            current.path = dest;
        }
        let mut add = Vec::new();
        for path in &paths {
            if let Ok(meta) = path.symlink_metadata() {
                ensure!(!meta.is_dir(), "请选择具体文件 · {}", path.display());
                add.push(path);
            }
        }
        if !add.is_empty() {
            run(command(root, "git")
                .args(["--literal-pathspecs", "add", "--"])
                .args(add))?;
        }
        run(command(root, "git")
            .args([
                "--literal-pathspecs",
                "commit",
                "--only",
                "-m",
                &format!("更新 {title}"),
                "--",
            ])
            .args(&paths))?;
    }
    git(root, &["push", "--", &remote, &format!("HEAD:{target}")])?;
    Ok(current.path)
}

pub fn needs_install(blog: &Blog) -> bool {
    !blog.root.join("node_modules/hexo/package.json").is_file()
        || !missing_renderers(blog).is_empty()
}

fn missing_renderers(blog: &Blog) -> Vec<String> {
    let mut packages = Vec::new();
    if let Some(theme) = &blog.theme_path {
        for ext in ["ejs", "pug"] {
            let name = format!("hexo-renderer-{ext}");
            if theme.join(format!("layout/post.{ext}")).is_file()
                && !blog.root.join("node_modules").join(&name).is_dir()
            {
                packages.push(name);
            }
        }
    }
    packages
}

pub fn install(blog: &Blog) -> Result<()> {
    ensure!(
        blog.root.join("package.json").is_file(),
        "缺少 package.json"
    );
    run(command(&blog.root, "npm")
        .args([
            "install",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
            "--no-save",
            "--no-package-lock",
        ])
        .args(missing_renderers(blog)))?;
    ensure!(!needs_install(blog), "请检查 package.json 中的 Hexo 依赖");
    Ok(())
}

fn hexo(blog: &Blog, temp: &TempDir, article: Option<&Path>) -> Result<Command> {
    blog.check_config()?;
    ensure!(!needs_install(blog), "请先安装博客依赖");
    let theme = blog
        .theme_path
        .as_ref()
        .with_context(|| format!("找不到 {} 主题", blog.theme))?;
    let source = blog.source.strip_prefix(&blog.root)?;
    let settings = serde_json::json!({
        "base": temp.path(), "config": blog.config.file_name().unwrap().to_string_lossy(),
        "theme": blog.theme, "themePath": theme, "source": source,
        "article": article.map(|path| path.strip_prefix(&blog.source)).transpose()?.map(|p| p.to_string_lossy().replace('\\',"/")),
        "previewRoute": article.and_then(|path| blog.files.iter().find(|entry| entry.path == path)).and_then(Entry::preview_route),
        "deploy": article.is_none()
    });
    let mut cmd = command(&blog.root, "node");
    cmd.arg("-e")
        .arg(concat!(
            include_str!("douban.js"),
            "\n",
            include_str!("hexo.cjs")
        ))
        .arg(settings.to_string());
    Ok(cmd)
}

pub struct Preview {
    process: PreviewProcess,
    pub url: String,
}

enum PreviewProcess {
    Hexo {
        child: Child,
        _temp: TempDir,
    },
    Local {
        _session: crate::preview::LocalPreview,
    },
}

impl Drop for PreviewProcess {
    fn drop(&mut self) {
        if let Self::Hexo { child, .. } = self {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Preview {
    pub fn start(blog: &Blog, path: &Path) -> Result<Self> {
        if needs_install(blog) {
            let session = crate::preview::LocalPreview::start(blog, path)?;
            return Ok(Self {
                url: session.url.clone(),
                process: PreviewProcess::Local { _session: session },
            });
        }
        let temp = TempDir::new()?;
        let config = crate::preview::read_config(&blog.config)?;
        let douban = crate::preview::douban::cache(blog, &config);
        if !douban.is_empty() {
            fs::write(
                temp.path().join("douban.json"),
                serde_json::to_vec(&douban)?,
            )?;
        }
        let log = temp.path().join("preview.log");
        let ready = temp.path().join("ready");
        let out = fs::File::create(&log)?;
        let child = hexo(blog, &temp, Some(path))?
            .stdin(Stdio::piped())
            .stdout(out.try_clone()?)
            .stderr(out)
            .spawn()
            .context("无法启动 Node.js")?;
        let mut session = Self {
            process: PreviewProcess::Hexo { child, _temp: temp },
            url: String::new(),
        };
        let start = Instant::now();
        loop {
            if ready.exists() {
                session.url = fs::read_to_string(ready)?;
                ensure!(session.url.starts_with("http://127.0.0.1:"), "预览地址无效");
                return Ok(session);
            }
            let PreviewProcess::Hexo { child, .. } = &mut session.process else {
                unreachable!()
            };
            if child.try_wait()?.is_some() {
                bail!("{}", message(&fs::read_to_string(log)?));
            }
            ensure!(start.elapsed() < Duration::from_secs(120), "Hexo 预览超时");
            thread::sleep(Duration::from_millis(70));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Publish {
    Hexo,
    Git,
}

impl Publish {
    pub fn name(self) -> &'static str {
        match self {
            Self::Hexo => "Hexo 部署",
            Self::Git => "Git 推送",
        }
    }
}

fn check_publish(entry: &Entry) -> Result<()> {
    ensure!(!entry.readonly, "该文件为只读");
    if entry.detected.is_none()
        && entry.previewable()
        && front_matter(&fs::read_to_string(&entry.path)?)
            .is_some_and(|data| data["published"].as_bool() == Some(false))
    {
        bail!("{} 设置了 published: false", entry.label);
    }
    Ok(())
}

pub fn deploy(blog: &Blog, mut entry: Entry) -> Result<PathBuf> {
    blog.check_config()?;
    check_publish(&entry)?;
    let temp = TempDir::new()?;
    let mut cmd = hexo(blog, &temp, None)?;
    if entry.section == Section::Drafts {
        entry.path = blog.promote(&entry.path)?;
    }
    run(&mut cmd)?;
    Ok(entry.path)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn background_commands_do_not_allocate_a_console() {
        const PROBE_FILE: &str = "GIORGIO_HEXO_CONSOLE_PROBE";
        if let Some(path) = env::var_os(PROBE_FILE) {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetConsoleWindow() -> *mut std::ffi::c_void;
            }
            fs::write(path, unsafe { GetConsoleWindow() }.is_null().to_string()).unwrap();
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let probe = dir.path().join("console.txt");
        let executable = env::current_exe().unwrap();
        let output = command(dir.path(), executable.to_str().unwrap())
            .args([
                "--exact",
                "runtime::tests::background_commands_do_not_allocate_a_console",
            ])
            .env(PROBE_FILE, &probe)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(probe).unwrap(), "true");
    }

    #[test]
    fn npm_batch_command_can_run_without_a_console() {
        let dir = tempfile::tempdir().unwrap();
        let probe = dir.path().join("console.txt");
        let executable = env::current_exe().unwrap();
        let script = dir.path().join("probe.cmd");
        fs::write(&script, "@echo off\r\n\"%GIORGIO_HEXO_PROBE_EXE%\" --exact runtime::tests::background_commands_do_not_allocate_a_console\r\n").unwrap();
        let output = command(dir.path(), script.to_str().unwrap())
            .env("GIORGIO_HEXO_PROBE_EXE", executable)
            .env("GIORGIO_HEXO_CONSOLE_PROBE", &probe)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(probe).unwrap(), "true");
        assert!(run(command(dir.path(), "npm").arg("--version")).is_ok());
    }
}
