use crate::blog::{Blog, Section};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use rquickjs::{CaughtError, Context as JsContext, Ctx, Exception, Runtime, function::Func};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
use tiny_http::{Header, Method, Response, ResponseBox, Server};

#[path = "preview/douban.rs"]
pub(crate) mod douban;

const URL_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

pub struct LocalPreview {
    server: Arc<Server>,
    thread: Option<thread::JoinHandle<()>>,
    pub url: String,
}

impl LocalPreview {
    pub fn start(blog: &Blog, path: &Path) -> Result<Self> {
        blog.check_config()?;
        let server = Arc::new(Server::http(("127.0.0.1", 0)).map_err(|e| anyhow::anyhow!(e))?);
        let host = server.server_addr().to_string();
        let origin = format!("http://{host}");
        let input = snapshot(blog, path, &origin)?;
        let source = blog.source.canonicalize()?;
        let theme = blog
            .theme_path
            .as_ref()
            .context("找不到博客主题")?
            .join("source");
        let assets = input["config"]["post_asset_folder"].as_bool() == Some(true);
        let (send, receive) = mpsc::sync_channel(1);
        let worker = server.clone();
        let thread = thread::Builder::new()
            .name("theme-preview".into())
            .spawn(move || {
                let start = || -> Result<(Engine, Value)> {
                    let engine = Engine::new(&input)?;
                    let manifest: Value = serde_json::from_str(
                        &engine.eval("JSON.stringify(__preview.manifest())")?,
                    )?;
                    let selected = manifest["selected"]
                        .as_str()
                        .context("找不到当前文章的预览路径")?;
                    engine.render(selected)?.context("主题未生成当前文章")?;
                    Ok((engine, manifest))
                };
                let (engine, manifest) = match start() {
                    Ok(value) => value,
                    Err(error) => {
                        let _ = send.send(Err(format!("{error:#}")));
                        return;
                    }
                };
                let root = input["config"]["root"].as_str().unwrap_or("/");
                let selected = manifest["selected"].as_str().unwrap();
                let encoded = selected
                    .split('/')
                    .map(|part| utf8_percent_encode(part, URL_SEGMENT).to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                if send.send(Ok(format!("{origin}{root}{encoded}"))).is_err() {
                    return;
                }
                while let Ok(request) = worker.recv() {
                    let response = serve(
                        &engine,
                        &request,
                        &host,
                        root,
                        (&source, &theme),
                        &manifest,
                        assets,
                    )
                    .unwrap_or_else(|error| {
                        Response::from_string(format!("主题预览失败\n{error:#}"))
                            .with_status_code(500)
                            .boxed()
                    });
                    let response = response
                        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
                        .with_header(
                            Header::from_bytes("X-Content-Type-Options", "nosniff").unwrap(),
                        );
                    let _ = request.respond(response);
                }
            })?;
        match receive.recv().context("主题预览未能启动")? {
            Ok(url) => Ok(Self {
                server,
                thread: Some(thread),
                url,
            }),
            Err(error) => {
                let _ = thread.join();
                bail!("{error}")
            }
        }
    }
}

impl Drop for LocalPreview {
    fn drop(&mut self) {
        self.server.unblock();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(
    engine: &Engine,
    request: &tiny_http::Request,
    host: &str,
    root: &str,
    roots: (&Path, &Path),
    manifest: &Value,
    assets: bool,
) -> Result<ResponseBox> {
    let (source, theme) = roots;
    if request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Host"))
        .map(|header| header.value.as_str())
        != Some(host)
        || !matches!(request.method(), Method::Get | Method::Head)
    {
        return Ok(Response::empty(403).boxed());
    }
    let not_found = || {
        Ok(Response::from_string("404 Not Found")
            .with_status_code(404)
            .boxed())
    };
    let url = request.url().split('?').next().unwrap_or("");
    let Ok(url) = percent_decode_str(url).decode_utf8() else {
        return not_found();
    };
    let Some(route) = url.strip_prefix(root) else {
        return not_found();
    };
    if !public_path(route) {
        return not_found();
    }
    if let Some((data, content_type)) = engine.render(route)? {
        return Ok(Response::from_string(data)
            .with_header(Header::from_bytes("Content-Type", content_type).unwrap())
            .boxed());
    }
    let mut paths = vec![
        (source.to_path_buf(), route.to_owned()),
        (theme.to_path_buf(), route.to_owned()),
    ];
    if assets && let Some(documents) = manifest["assets"].as_array() {
        for document in documents {
            let prefix = document["path"].as_str().unwrap_or("");
            if let Some(file) = route.strip_prefix(prefix) {
                let asset_root = source
                    .join(document["source"].as_str().unwrap_or(""))
                    .with_extension("");
                if asset_root
                    .canonicalize()
                    .is_ok_and(|path| path.starts_with(source))
                {
                    paths.push((asset_root, file.to_owned()));
                }
            }
        }
    }
    for (base, file) in paths {
        if !public_path(&file) {
            continue;
        }
        let Ok(base) = base.canonicalize() else {
            continue;
        };
        let path = base.join(file);
        if path.is_file() && path.canonicalize()?.starts_with(&base) {
            let mime = mime_guess::from_path(&path)
                .first_or_octet_stream()
                .to_string();
            return Ok(Response::from_file(fs::File::open(&path)?)
                .with_header(Header::from_bytes("Content-Type", mime).unwrap())
                .boxed());
        }
    }
    not_found()
}

fn public_path(path: &str) -> bool {
    !path.contains(['\\', '\0'])
        && path.split('/').all(|part| !part.starts_with(['.', '_']))
        && !matches!(
            Path::new(path)
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "md" | "markdown" | "mdown" | "ejs" | "pug" | "yml" | "yaml"
        )
}

pub(crate) fn read_config(path: &Path) -> Result<Value> {
    if !path.is_file() {
        return Ok(json!({}));
    }
    let data: Value = serde_yaml::from_str(&fs::read_to_string(path)?)
        .with_context(|| format!("无法读取配置 · {}", path.display()))?;
    Ok(if data.is_null() { json!({}) } else { data })
}

fn merge(base: &mut Value, extra: Value) {
    if let (Some(base), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            merge(base.entry(key).or_insert(Value::Null), value.clone());
        }
    } else {
        *base = extra;
    }
}

fn read_tree(
    root: &Path,
    folder: &Path,
    extensions: &[&str],
    files: &mut BTreeMap<String, String>,
) -> Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if entry.file_name().to_string_lossy().starts_with('.') || kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            read_tree(root, &path, extensions, files)?;
        } else if extensions.contains(&path.extension().and_then(|s| s.to_str()).unwrap_or("")) {
            files.insert(
                path.strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/"),
                fs::read_to_string(path)?,
            );
        }
    }
    Ok(())
}

fn metadata(text: &str) -> Result<(Value, &str)> {
    let text = text.trim_start_matches('\u{feff}');
    let header = text.strip_prefix("---\n").unwrap_or(text);
    let explicit = header.len() != text.len();
    let mut offset = 0;
    for line in header.split_inclusive('\n') {
        if line.trim_end() == "---" {
            let data: Value = match serde_yaml::from_str(&header[..offset]) {
                Ok(value) => value,
                Err(error) if explicit => return Err(error).context("文章元数据解析失败"),
                Err(_) => break,
            };
            if !explicit && !data.is_object() {
                break;
            }
            if data.is_object() || data.is_null() {
                return Ok((
                    if data.is_null() { json!({}) } else { data },
                    &header[offset + line.len()..],
                ));
            }
            break;
        }
        offset += line.len();
    }
    Ok((json!({}), text))
}

fn timezone(config: &Value) -> Result<Tz> {
    let name = config["timezone"]
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| iana_time_zone::get_timezone().ok())
        .unwrap_or_else(|| "UTC".into());
    name.parse()
        .with_context(|| format!("无效的博客时区 · {name}"))
}

fn parse_date(value: &str, zone: Tz) -> Result<DateTime<Tz>> {
    if let Ok(date) = DateTime::parse_from_rfc3339(value) {
        return Ok(date.with_timezone(&zone));
    }
    for pattern in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(date) = NaiveDateTime::parse_from_str(value, pattern) {
            return zone
                .from_local_datetime(&date)
                .earliest()
                .context("该时间在博客时区中不存在");
        }
    }
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        return zone
            .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
            .earliest()
            .context("该日期在博客时区中不存在");
    }
    bail!("日期格式无效 · {value}")
}

fn format_date(value: String, pattern: String, zone: Tz) -> String {
    let Ok(date) = parse_date(&value, zone) else {
        return value;
    };
    let tokens = [
        ("YYYY", "%Y"),
        ("YY", "%y"),
        ("MMMM", "%B"),
        ("MMM", "%b"),
        ("MM", "%m"),
        ("M", "%-m"),
        ("DD", "%d"),
        ("D", "%-d"),
        ("dddd", "%A"),
        ("ddd", "%a"),
        ("HH", "%H"),
        ("H", "%-H"),
        ("hh", "%I"),
        ("mm", "%M"),
        ("ss", "%S"),
        ("A", "%p"),
        ("Z", "%:z"),
    ];
    let mut rest = pattern.as_str();
    let mut format = String::new();
    while !rest.is_empty() {
        if let Some(literal) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
            format.push_str(&literal.0.replace('%', "%%"));
            rest = literal.1;
        } else if let Some((token, replacement)) =
            tokens.iter().find(|(token, _)| rest.starts_with(token))
        {
            format.push_str(replacement);
            rest = &rest[token.len()..];
        } else {
            let character = rest.chars().next().unwrap();
            if character == '%' {
                format.push('%');
            }
            format.push(character);
            rest = &rest[character.len_utf8()..];
        }
    }
    date.format(&format).to_string()
}

fn snapshot(blog: &Blog, selected: &Path, origin: &str) -> Result<Value> {
    let theme_path = blog
        .theme_path
        .as_ref()
        .with_context(|| format!("找不到 {} 主题", blog.theme))?;
    let mut config = read_config(&blog.config)?;
    ensure!(config.is_object(), "博客配置需为键值映射");
    let zone = timezone(&config)?;
    let original_url = config["url"]
        .as_str()
        .unwrap_or("http://localhost")
        .to_owned();
    let root = config["root"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| {
            url::Url::parse(&original_url)
                .map(|url| url.path().to_owned())
                .unwrap_or_else(|_| "/".into())
        });
    let root = format!("/{}/", root.trim_matches('/')).replace("//", "/");
    config["root"] = json!(root);
    config["url"] = json!(format!("{origin}{}", root.trim_end_matches('/')));
    let mut theme = read_config(&theme_path.join("_config.yml"))?;
    for ext in ["yml", "yaml", "json"] {
        let file = blog.root.join(format!("_config.{}.{ext}", blog.theme));
        if file.is_file() {
            merge(&mut config["theme_config"], read_config(&file)?);
            break;
        }
    }
    if config["theme_config"].is_object() {
        merge(&mut theme, config["theme_config"].clone());
    }
    let mut templates = BTreeMap::new();
    read_tree(
        &theme_path.join("layout"),
        &theme_path.join("layout"),
        &["ejs"],
        &mut templates,
    )?;
    ensure!(
        !templates.is_empty(),
        "免安装预览目前支持 EJS 主题，当前主题没有 EJS 模板"
    );
    let mut scripts = BTreeMap::new();
    read_tree(
        theme_path,
        &theme_path.join("scripts"),
        &["js", "cjs"],
        &mut scripts,
    )?;
    let mut project_scripts = BTreeMap::new();
    read_tree(
        &blog.root,
        &blog.root.join("scripts"),
        &["js", "cjs"],
        &mut project_scripts,
    )?;
    scripts.extend(
        project_scripts
            .into_iter()
            .map(|(name, script)| (format!("project/{name}"), script)),
    );
    let mut data_files = BTreeMap::new();
    read_tree(
        &blog.source.join("_data"),
        &blog.source.join("_data"),
        &["yml", "yaml", "json"],
        &mut data_files,
    )?;
    let mut data = json!({});
    for (file, text) in data_files {
        let parsed: Value =
            serde_yaml::from_str(&text).with_context(|| format!("数据文件解析失败 · {file}"))?;
        let key = Path::new(&file).with_extension("");
        let mut target = &mut data;
        let components = key.components().collect::<Vec<_>>();
        for (index, part) in components.iter().enumerate() {
            let Component::Normal(part) = part else {
                continue;
            };
            let key = part.to_string_lossy().to_string();
            if index + 1 == components.len() {
                target[&key] = parsed.clone();
            } else {
                target = target
                    .as_object_mut()
                    .context("数据文件名称冲突")?
                    .entry(key)
                    .or_insert(json!({}));
            }
        }
    }
    let selected = selected.canonicalize()?;
    ensure!(
        selected.starts_with(&blog.source),
        "预览文件需位于博客内容目录内"
    );
    let selected_source = selected
        .strip_prefix(&blog.source)?
        .to_string_lossy()
        .replace('\\', "/");
    let mut documents = Vec::new();
    for entry in blog.files.iter().filter(|entry| {
        entry.detected.is_none() && (entry.previewable() || entry.section == Section::Templates)
    }) {
        if !entry.path.starts_with(&blog.source) {
            continue;
        }
        let current = entry.path == selected;
        if entry.section == Section::Drafts && !current {
            continue;
        }
        let raw = fs::read_to_string(&entry.path)?.replace("\r\n", "\n");
        let (mut document, body) = metadata(&raw).with_context(|| entry.label.clone())?;
        if document["published"].as_bool() == Some(false) && !current {
            continue;
        }
        let is_post = matches!(entry.section, Section::Posts | Section::Drafts);
        if !document["title"].is_string() {
            document["title"] = json!(entry.title);
        }
        if document["layout"].is_null() {
            document["layout"] = json!(if is_post { "post" } else { "page" });
        }
        let modified: DateTime<Utc> = entry.path.metadata()?.modified()?.into();
        for key in ["date", "updated"] {
            let value = match document[key].as_str() {
                Some(value) => parse_date(value, zone)?,
                None => modified.with_timezone(&zone),
            };
            document[key] = json!(value.to_rfc3339());
        }
        document["source"] = json!(
            entry
                .path
                .strip_prefix(&blog.source)?
                .to_string_lossy()
                .replace('\\', "/")
        );
        document["_post"] = json!(is_post);
        document["content"] = json!(if entry.language() == "html" {
            body.to_owned()
        } else {
            render_markdown(body)?
        });
        documents.push(document);
    }
    Ok(
        json!({ "config": config, "theme": theme, "templates": templates, "scripts": scripts, "data": data, "documents": documents, "douban": douban::cache(blog, &config), "selected": selected_source, "previewRoute": blog.files.iter().find(|entry| entry.path == selected).and_then(|entry| entry.preview_route()) }),
    )
}

fn render_markdown(text: &str) -> Result<String> {
    let mut options = markdown::Options::gfm();
    options.compile.allow_dangerous_html = true;
    markdown::to_html_with_options(text, &options)
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}

struct Engine {
    context: JsContext,
    runtime: Runtime,
}

impl Engine {
    fn new(input: &Value) -> Result<Self> {
        let runtime = Runtime::new().map_err(|error| anyhow::anyhow!(error.to_string()))?;
        runtime.set_memory_limit(128 * 1024 * 1024);
        runtime.set_max_stack_size(1024 * 1024);
        let context =
            JsContext::full(&runtime).map_err(|error| anyhow::anyhow!(error.to_string()))?;
        let zone = timezone(&input["config"])?;
        context
            .with(|ctx| -> rquickjs::Result<()> {
                ctx.globals().set(
                    "__markdown",
                    Func::from(|ctx: Ctx<'_>, text: String| {
                        render_markdown(&text)
                            .map_err(|error| Exception::throw_message(&ctx, &error.to_string()))
                    }),
                )?;
                ctx.globals().set(
                    "__date",
                    Func::from(move |value: String, pattern: String| {
                        format_date(value, pattern, zone)
                    }),
                )?;
                Ok(())
            })
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        let engine = Self { context, runtime };
        engine.eval(&format!(
            "{}\nvar __preview = ({} )({}); 'ready'",
            include_str!("douban.js"),
            include_str!("preview.js"),
            serde_json::to_string(input)?
        ))?;
        Ok(engine)
    }

    fn eval(&self, script: &str) -> Result<String> {
        let start = Instant::now();
        self.runtime.set_interrupt_handler(Some(Box::new(move || {
            start.elapsed() > Duration::from_secs(5)
        })));
        self.context.with(|ctx| {
            ctx.eval::<String, _>(script)
                .map_err(|error| anyhow::anyhow!(CaughtError::from_error(&ctx, error).to_string()))
        })
    }

    fn render(&self, route: &str) -> Result<Option<(String, String)>> {
        let output = self.eval(&format!(
            "JSON.stringify(__preview.render({}))",
            serde_json::to_string(route)?
        ))?;
        serde_json::from_str(&output).context("主题未返回有效的页面")
    }
}
