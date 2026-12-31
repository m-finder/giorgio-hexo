use super::public_path;
use crate::{blog::Blog, runtime};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};

fn published(blog: &Blog, public: Option<&Path>, path: &str) -> Option<String> {
    if let Some(base) = public
        && let Ok(file) = base.join(path).canonicalize()
        && file.starts_with(base)
        && file.is_file()
        && let Ok(body) = fs::read_to_string(file)
        && !body.is_empty()
    {
        return Some(body);
    }
    if !blog.root.join(".git").exists() {
        return None;
    }
    ["refs/remotes/origin/gh-pages", "refs/heads/gh-pages"]
        .into_iter()
        .find_map(|branch| {
            runtime::git(
                &blog.root,
                &["cat-file", "blob", &format!("{branch}:{path}")],
            )
            .ok()
            .filter(|body| !body.is_empty())
        })
}

fn script_path(tag: &str) -> Option<String> {
    let (attrs, _) = tag.split_once('>')?;
    let (_, src) = attrs.split_once("src=")?;
    let (_, name) = src.split_once("js/douban/")?;
    let name = name.split(['"', '\'', '?', '#']).next()?;
    (name.ends_with(".js") && !name.contains(['/', ':']) && public_path(name))
        .then(|| format!("js/douban/{name}"))
}

pub(crate) fn cache(blog: &Blog, config: &Value) -> BTreeMap<String, Value> {
    let mut files = BTreeMap::new();
    let Some(douban) = config["douban"].as_object() else {
        return files;
    };
    let dir = Path::new(config["public_dir"].as_str().unwrap_or("public"));
    let public = dir
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        .then(|| blog.root.join(dir).canonicalize().ok())
        .flatten()
        .filter(|path| path.starts_with(&blog.root) && *path != blog.root);
    let read = |path: &str| published(blog, public.as_deref(), path);
    for kind in ["book", "movie", "game", "song"] {
        let Some(page) = douban.get(kind).filter(|page| page.is_object()) else {
            continue;
        };
        let mut path = page["path"]
            .as_str()
            .unwrap_or("")
            .trim_matches('/')
            .to_owned();
        if path.is_empty() {
            path = format!("{kind}s");
        }
        if !path.ends_with(".html") {
            path.push_str("/index.html");
        }
        if !public_path(&path) || path.contains([':', '?', '#']) {
            continue;
        }
        let mut entry = json!({"path": path});
        if let Some(html) = read(&path) {
            let mut scripts = html.split("<script").skip(1).filter_map(script_path);
            if let (Some(runtime), Some(init)) = (scripts.next(), scripts.next()) {
                if !files.contains_key(&runtime)
                    && let Some(js) = read(&runtime)
                {
                    files.insert(runtime.clone(), Value::String(js));
                }
                entry["script"] = Value::String(runtime);
                entry["init"] = json!(read(&init));
            }
            if let Some((_, style)) = html.split_once("data:text/css;base64,") {
                entry["css"] = json!(style.split(['"', '\'']).next());
            }
        }
        files.insert(kind.to_owned(), entry);
    }
    files
}
