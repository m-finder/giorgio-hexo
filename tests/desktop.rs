#![allow(dead_code)]

#[path = "../src/blog.rs"]
mod blog;
#[path = "../src/browser.rs"]
mod browser;
#[path = "../src/preview.rs"]
mod preview;
#[path = "../src/runtime.rs"]
mod runtime;

use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

struct Desktop {
    browser: Option<browser::Browser>,
    preview: Option<runtime::Preview>,
    root: PathBuf,
    article: PathBuf,
    messages: mpsc::Sender<String>,
    hosts: Vec<String>,
    stage: u8,
    previous_document: String,
    initialized: bool,
    keyboard: bool,
    external: BTreeSet<String>,
}

fn bounds(window: &Window, width: f64, height: f64) -> wry::Rect {
    let scale = f64::from(window.scale_factor());
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(0., 54.)
            .to_physical::<i32>(scale)
            .into(),
        size: wry::dpi::LogicalSize::new(width, height)
            .to_physical::<u32>(scale)
            .into(),
    }
}

impl Desktop {
    fn open_browser(&mut self, window: &Window, width: f64, height: f64) -> Result<()> {
        self.initialized = false;
        let sender = self.messages.clone();
        self.browser = Some(browser::Browser::new(
            window,
            &self.preview.as_ref().unwrap().url,
            bounds(window, width, height),
            move |message| {
                let _ = sender.send(message.to_owned());
            },
        )?);
        Ok(())
    }

    fn advance(&mut self, message: &str, window: &mut Window) -> Result<bool> {
        ensure!(
            !message.ends_with("/comments/embed"),
            "Comment iframe was opened externally: {message}"
        );
        if message == "ready" {
            self.initialized = true;
            return Ok(false);
        }
        if message == "back" {
            self.keyboard = true;
            return Ok(false);
        }
        if matches!(
            message,
            "https://example.com/preview"
                | "https://example.com/friend"
                | "https://movie.douban.com/subject/123/"
                | "https://book.douban.com/subject/456/"
        ) {
            self.external.insert(message.to_owned());
            return Ok(false);
        }
        ensure!(
            self.initialized,
            "Preview initialization script did not run"
        );
        let page: Value = serde_json::from_str(message).context("Invalid WebView response")?;
        ensure!(page["error"].is_null(), "WebView: {}", page["error"]);
        ensure!(
            page["color"] == "rgb(19, 47, 91)",
            "Stylesheet failed to load: {page}"
        );
        ensure!(
            page["asset"] == "静态资源",
            "Static asset failed to load: {page}"
        );
        ensure!(
            page["comments"] == true,
            "Comment iframe failed to load: {page}"
        );
        if page["title"] == "预览文章" {
            ensure!(
                page["postAsset"] == "文章资源",
                "Post asset failed to load: {page}"
            );
        }
        match self.stage {
            0 => {
                ensure!(
                    page["title"] == "预览文章" && page["content"] == "初始内容",
                    "First render: {page}"
                );
                ensure!(
                    page["width"] == 800 && page["height"] == 500,
                    "Initial bounds: {page}"
                );
                window.resize(size(px(620.), px(480.)));
                self.browser
                    .as_ref()
                    .unwrap()
                    .resize(bounds(window, 420., 280.));
                self.stage = 1;
            }
            1 => {
                if page["width"] != 420 || page["height"] != 280 {
                    return Ok(false);
                }
                let about =
                    url::Url::parse(&self.preview.as_ref().unwrap().url)?.join("../about/")?;
                self.browser.as_ref().unwrap().navigate(about.as_str())?;
                self.initialized = false;
                self.stage = 2;
            }
            2 => {
                if page["title"] != "关于" {
                    return Ok(false);
                }
                ensure!(page["content"] == "关于内容", "Page navigation: {page}");
                fs::write(&self.article, "---\ntitle: 预览文章\n---\n更新后的内容")?;
                let session =
                    runtime::Preview::start(&blog::Blog::open(&self.root)?, &self.article)?;
                self.hosts
                    .push(url::Url::parse(&session.url)?.authority().to_owned());
                self.browser.as_ref().unwrap().navigate(&session.url)?;
                self.initialized = false;
                self.preview = Some(session);
                self.stage = 3;
            }
            3 => {
                if page["title"] != "预览文章" {
                    return Ok(false);
                }
                ensure!(
                    page["content"] == "更新后的内容",
                    "Refresh used stale content: {page}"
                );
                self.previous_document = page["document"].as_str().unwrap().to_owned();
                self.browser = None;
                self.open_browser(window, 420., 280.)?;
                self.stage = 4;
            }
            4 => {
                if page["document"] == self.previous_document {
                    return Ok(false);
                }
                ensure!(
                    page["content"] == "更新后的内容",
                    "Reopening preview: {page}"
                );
                ensure!(
                    page["width"] == 420 && page["height"] == 280,
                    "Reopened bounds: {page}"
                );
                ensure!(self.keyboard, "WebView keyboard bridge did not run");
                ensure!(
                    self.external.len() == 4,
                    "External links were not forwarded to the host: {:?}",
                    self.external
                );
                self.browser = None;
                self.preview = None;
                for host in &self.hosts {
                    ensure!(
                        std::net::TcpStream::connect(host).is_err(),
                        "Preview server leaked: {host}"
                    );
                }
                return Ok(true);
            }
            _ => unreachable!(),
        }
        Ok(false)
    }
}

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0xffffff))
    }
}

fn main() {
    #[cfg(all(windows, not(debug_assertions)))]
    {
        let executable = fs::read(env!("CARGO_BIN_EXE_giorgio-hexo")).unwrap();
        let pe = u32::from_le_bytes(executable[60..64].try_into().unwrap()) as usize;
        assert_eq!(&executable[pe..pe + 4], b"PE\0\0");
        let offset = pe + 24 + 68;
        let subsystem = u16::from_le_bytes(executable[offset..offset + 2].try_into().unwrap());
        assert_eq!(
            subsystem, 2,
            "The release application must use the Windows GUI subsystem"
        );
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(90));
        eprintln!("Native preview test exceeded 90 seconds");
        std::process::exit(1);
    });
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("中文 preview");
    for folder in [
        "content/_posts/你好 世界",
        "content/about",
        "themes/ink/layout",
        "themes/ink/source/css",
    ] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let comments = Arc::new(tiny_http::Server::http(("127.0.0.1", 0)).unwrap());
    let comment_url = format!("http://{}/comments/embed", comments.server_addr());
    let comment_server = comments.clone();
    let comment_thread = std::thread::spawn(move || {
        while let Ok(request) = comment_server.recv() {
            let response = tiny_http::Response::from_string(
                "<!doctype html><html><body>Comments<script>parent.postMessage('comments-loaded', '*')</script></body></html>",
            )
            .with_header(tiny_http::Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap());
            let _ = request.respond(response);
        }
    });
    let template = r#"<!doctype html><html><head><meta charset="utf-8">
<link rel="stylesheet" href="<%= url_for('css/main.css') %>"></head>
<body><h1><%= page.title %></h1><article data-post="<%= is_post() %>"><%- page.content %></article>
<a href="https://example.com/friend" target="_blank" rel="noopener noreferrer">Friend</a>
<a href="https://movie.douban.com/subject/123/">Movie</a>
<a href="https://book.douban.com/subject/456/" download>Book</a>
<iframe src="COMMENT_URL"></iframe>
<script>
const id = Math.random().toString(36);
let themeClicks = 0;
document.addEventListener('click', () => themeClicks++);
const commentsReady = new Promise((resolve, reject) => {
  const timeout = setTimeout(() => reject(Error('Comment iframe failed to load')), 5000);
  window.addEventListener('message', event => {
    const frame = document.querySelector('iframe');
    if (event.source === frame.contentWindow && event.origin === new URL(frame.src).origin &&
        event.data === 'comments-loaded') {
      clearTimeout(timeout);
      resolve(true);
    }
  });
});
async function report() {
  try {
    window.open('https://example.com/preview');
    for (const link of document.querySelectorAll('a')) {
      if (link.dispatchEvent(new MouseEvent('click', {bubbles: true, cancelable: true}))) {
        throw Error('External link was not intercepted: ' + link.href);
      }
    }
    if (themeClicks) throw Error('External links reached theme click handlers');
    const read = async url => { const r = await fetch(url); if (!r.ok) throw Error(url + ': ' + r.status); return r.text(); };
    const post = document.querySelector('article').dataset.post === 'true';
    window.ipc.postMessage(JSON.stringify({
      document: id, title: document.querySelector('h1').textContent,
      content: document.querySelector('article').textContent.trim(),
      color: getComputedStyle(document.body).color,
      asset: await read('<%= url_for('shared.txt') %>'),
      postAsset: post ? await read('photo.txt') : null,
      comments: await commentsReady,
      width: innerWidth, height: innerHeight
    }));
    document.dispatchEvent(new KeyboardEvent('keydown', {key: 'Escape'}));
  } catch (error) { window.ipc.postMessage(JSON.stringify({error: String(error)})); }
}
window.addEventListener('load', report);
let resizing;
window.addEventListener('resize', () => { clearTimeout(resizing); resizing = setTimeout(report, 100); });
</script></body></html>"#.replace("COMMENT_URL", &comment_url);
    for (file, content) in [
        (
            "_config.yml",
            "theme: ink\nsource_dir: content\nroot: /blog/\npermalink: :title/\npost_asset_folder: true\n",
        ),
        (
            "content/_posts/你好 世界.md",
            "---\ntitle: 预览文章\n---\n初始内容",
        ),
        ("content/_posts/你好 世界/photo.txt", "文章资源"),
        ("content/about/index.md", "---\ntitle: 关于\n---\n关于内容"),
        ("content/shared.txt", "静态资源"),
        ("themes/ink/layout/post.ejs", template.as_str()),
        ("themes/ink/layout/page.ejs", template.as_str()),
        (
            "themes/ink/source/css/main.css",
            "body{margin:0;color:rgb(19,47,91)}",
        ),
    ] {
        fs::write(root.join(file), content).unwrap();
    }
    let blog = blog::Blog::open(&root).unwrap();
    let root = blog.root.clone();
    let article = blog.source.join("_posts/你好 世界.md");
    let session = runtime::Preview::start(&blog, &article).unwrap();
    let host = url::Url::parse(&session.url)
        .unwrap()
        .authority()
        .to_owned();
    let (send, receive) = mpsc::channel();
    let completed = Arc::new(AtomicBool::new(false));
    let result = completed.clone();
    browser::application().run(move |cx| {
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(40.), px(40.)),
                    size(px(900.), px(650.)),
                ))),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|_| {
                    let mut desktop = Desktop {
                        browser: None,
                        preview: Some(session),
                        root,
                        article,
                        messages: send,
                        hosts: vec![host],
                        stage: 0,
                        previous_document: String::new(),
                        initialized: false,
                        keyboard: false,
                        external: BTreeSet::new(),
                    };
                    desktop.open_browser(window, 800., 500.).unwrap();
                    desktop
                })
            },
        );
        cx.spawn(async move |cx| {
            let run = async {
                let window = window.await?;
                let started = Instant::now();
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(10))
                        .await;
                    ensure!(
                        started.elapsed() < Duration::from_secs(60),
                        "Native preview timed out"
                    );
                    #[cfg(target_os = "linux")]
                    cx.update(|_| browser::pump_events());
                    while let Ok(message) = receive.try_recv() {
                        let done = window
                            .update(cx, |this, window, _| this.advance(&message, window))??;
                        if done {
                            return Ok(());
                        }
                    }
                }
            }
            .await;
            if let Err(error) = run {
                eprintln!("Native preview failed: {error:#}");
                std::process::exit(1);
            }
            println!("Native preview: render, assets, resize, navigation, refresh, reopen and cleanup passed");
            result.store(true, Ordering::SeqCst);
            cx.update(|cx| cx.quit());
        })
        .detach();
        cx.activate(true);
    });
    comments.unblock();
    comment_thread.join().unwrap();
    assert!(
        completed.load(Ordering::SeqCst),
        "Desktop test did not finish"
    );
}
