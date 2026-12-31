use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Local};
use serde_yaml::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Section {
    Posts,
    Drafts,
    Pages,
    Moments,
    Links,
    Albums,
    Footprints,
    Config,
    Templates,
}

impl Section {
    fn document_directory(self) -> Option<&'static str> {
        match self {
            Self::Posts => Some("_posts"),
            Self::Drafts => Some("_drafts"),
            Self::Pages => Some(""),
            Self::Albums => Some("gallery"),
            Self::Footprints => Some("footprint"),
            _ => None,
        }
    }

    pub const ALL: [Self; 9] = [
        Self::Posts,
        Self::Drafts,
        Self::Pages,
        Self::Moments,
        Self::Links,
        Self::Albums,
        Self::Footprints,
        Self::Config,
        Self::Templates,
    ];
    pub const DATA: [Self; 5] = [
        Self::Moments,
        Self::Links,
        Self::Albums,
        Self::Footprints,
        Self::Config,
    ];

    pub fn is_optional(self) -> bool {
        self != Self::Config && Self::DATA.contains(&self)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Posts => "文章",
            Self::Drafts => "草稿",
            Self::Pages => "页面",
            Self::Moments => "说说",
            Self::Links => "友链",
            Self::Albums => "相册",
            Self::Footprints => "足迹",
            Self::Config => "配置",
            Self::Templates => "模板",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PostCategory {
    Named(Vec<String>),
    Uncategorized,
}

impl PostCategory {
    fn parse(data: &Value) -> BTreeSet<Self> {
        fn items(value: &Value) -> &[Value] {
            match value {
                Value::Sequence(values) => values,
                _ => std::slice::from_ref(value),
            }
        }
        let mut categories = BTreeSet::new();
        let mut add_path = |items: &[Value]| {
            let mut path = Vec::new();
            for item in items {
                let name = match item {
                    Value::String(s) if !s.trim().is_empty() => s.trim().to_owned(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                path.push(name);
                categories.insert(Self::Named(path.clone()));
            }
        };
        let value = data
            .get("categories")
            .filter(|v| !v.is_null())
            .unwrap_or(&data["category"]);
        let values = items(value);
        if values.iter().any(Value::is_sequence) {
            for value in values {
                add_path(items(value));
            }
        } else {
            add_path(values);
        }
        if categories.is_empty() {
            categories.insert(Self::Uncategorized);
        }
        categories
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub label: String,
    pub title: String,
    pub date: String,
    pub post_categories: BTreeSet<PostCategory>,
    pub section: Section,
    pub detected: Option<Section>,
    pub readonly: bool,
}

fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

impl Entry {
    pub fn can_move_to(&self, section: Section) -> bool {
        !self.readonly
            && self.section != section
            && if self.detected.is_some() {
                Section::DATA.contains(&section)
            } else {
                self.section.document_directory().is_some()
                    && section.document_directory().is_some()
                    && self.language() == "markdown"
            }
    }

    fn detect_data(&mut self, text: &str, has_album_pages: bool) {
        self.detected = Some(match data_section(text).unwrap_or(Section::Config) {
            Section::Albums if has_album_pages => Section::Config,
            section => section,
        });
    }

    pub fn previewable(&self) -> bool {
        self.preview_route().is_some()
            || self.detected.is_none()
                && matches!(
                    self.section,
                    Section::Posts
                        | Section::Drafts
                        | Section::Pages
                        | Section::Albums
                        | Section::Footprints
                )
    }

    pub fn preview_route(&self) -> Option<&'static str> {
        match self.section {
            Section::Moments => Some("shuo/index.html"),
            Section::Links => Some("link/index.html"),
            Section::Footprints if self.detected.is_some() => Some("footprint/index.html"),
            _ => None,
        }
    }

    pub fn classify(&mut self, manual: Option<Section>) {
        if let Some(detected) = self.detected {
            self.section = manual
                .filter(|s| Section::DATA.contains(s))
                .unwrap_or(detected);
        }
    }

    pub fn language(&self) -> &'static str {
        match extension(&self.path).as_str() {
            "md" | "markdown" | "mdown" => "markdown",
            "yml" | "yaml" => "yaml",
            "json" => "json",
            "js" | "mjs" | "cjs" => "javascript",
            "css" => "css",
            "html" | "htm" => "html",
            "ejs" => "ejs",
            _ => "text",
        }
    }
    pub fn matches(&self, section: Section, category: Option<&PostCategory>, search: &str) -> bool {
        if category.is_some_and(|c| !self.post_categories.contains(c)) {
            return false;
        }
        if search.is_empty() {
            return self.section == section;
        }
        self.title.to_lowercase().contains(search) || self.label.to_lowercase().contains(search)
    }
}

fn has_albums(data: &Value) -> bool {
    [&data["albums"], &data["gallery"]["albums"]]
        .into_iter()
        .any(|list| {
            list.as_sequence().is_some_and(|items| {
                !items.is_empty()
                    && items.iter().all(|item| {
                        (item["title"].is_string() || item["name"].is_string())
                            && (item["path"].is_string() || item["url"].is_string())
                    })
            })
        })
}

fn data_section(text: &str) -> Option<Section> {
    fn record(item: &Value) -> Option<Section> {
        let has = |keys: &[&str]| {
            keys.iter()
                .any(|k| item[*k].is_string() || item[*k].is_number())
        };
        if item["link_list"].is_sequence() {
            return Some(Section::Links);
        }
        for key in ["links", "friends", "essay_list", "shuoshuo_list", "moments"] {
            if let Some(group) = list(&item[key]) {
                return Some(group);
            }
        }
        if has(&["title"]) && has(&["site", "summary", "updated", "published", "date"]) {
            return None;
        }
        if has(&["date", "time", "datetime", "created_at", "timestamp"])
            && has(&["content", "text", "message"])
        {
            return Some(Section::Moments);
        }
        if has(&["date"])
            && (item["province"].is_string()
                || item["city"].is_string()
                || (item["longitude"].is_number() && item["latitude"].is_number()))
        {
            return Some(Section::Footprints);
        }
        if has(&["name", "title"]) && has(&["path"]) && has(&["cover", "image"]) {
            return Some(Section::Albums);
        }
        if has(&["name", "title"])
            && ["link", "url", "href"].iter().any(|key| {
                item[*key].as_str().is_some_and(|url| {
                    url.starts_with("https://")
                        || url.starts_with("http://")
                        || url.starts_with("//")
                })
            })
        {
            return Some(Section::Links);
        }
        None
    }
    fn list(value: &Value) -> Option<Section> {
        let items = value.as_sequence()?;
        let first = record(items.first()?)?;
        items
            .iter()
            .skip(1)
            .all(|item| record(item) == Some(first))
            .then_some(first)
    }
    let data = serde_yaml::from_str::<Value>(text).ok()?;
    if has_albums(&data) {
        return Some(Section::Albums);
    }
    if let Some(map) = data.as_mapping() {
        let mut matches = map
            .iter()
            .filter(|(key, _)| {
                !matches!(key.as_str(), Some("menu" | "nav" | "navigation" | "social"))
            })
            .filter_map(|(_, value)| list(value));
        if let Some(first) = matches.next()
            && matches.all(|kind| kind == first)
        {
            return Some(first);
        }
    }
    Some(list(&data).unwrap_or(Section::Config))
}

#[derive(Clone, Debug)]
pub struct Blog {
    pub root: PathBuf,
    pub config: PathBuf,
    pub title: String,
    pub source: PathBuf,
    pub theme: String,
    pub theme_path: Option<PathBuf>,
    pub files: Vec<Entry>,
    pub templates: Vec<String>,
    pub config_error: Option<String>,
    pub use_actions: bool,
    pattern: String,
    case: i64,
    assets: bool,
}

fn valid_relative(path: &Path) -> bool {
    path.components()
        .any(|part| matches!(part, Component::Normal(_)))
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

fn inside(root: &Path, path: &Path) -> Result<()> {
    let nearest = path
        .ancestors()
        .find(|p| p.symlink_metadata().is_ok())
        .context("目录不存在")?;
    ensure!(
        nearest.canonicalize()?.starts_with(root),
        "路径超出了博客目录"
    );
    Ok(())
}

pub fn front_matter(text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}');
    let text = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))
        .unwrap_or(text);
    let (header, _) = text.split_once("\n---")?;
    serde_yaml::from_str(header).ok()
}

fn read_metadata(entry: &mut Entry) {
    let path = &entry.path;
    let mut buf = Vec::new();
    let _ = fs::File::open(path).and_then(|f| f.take(16384).read_to_end(&mut buf));
    let text = String::from_utf8_lossy(&buf);
    let data = front_matter(&text).unwrap_or_default();
    if matches!(entry.section, Section::Pages | Section::Templates) {
        entry.section = if data["layout"]
            .as_str()
            .is_some_and(|layout| !matches!(layout.trim(), "" | "page" | "post" | "false"))
            && text
                .split_once("\n---")
                .is_some_and(|(_, body)| body.trim().is_empty())
            && path
                .metadata()
                .is_ok_and(|metadata| metadata.len() == buf.len() as u64)
        {
            Section::Templates
        } else {
            Section::Pages
        };
    }
    if entry.section == Section::Posts {
        entry.post_categories = PostCategory::parse(&data);
    }
    entry.title = data["title"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
    entry.date = data["date"]
        .as_str()
        .map(|s| s.chars().take(10).collect())
        .or_else(|| {
            path.metadata()
                .ok()?
                .modified()
                .ok()
                .map(|d| DateTime::<Local>::from(d).format("%Y-%m-%d").to_string())
        })
        .unwrap_or_default();
}

impl Blog {
    pub fn visible_sections(&self) -> impl Iterator<Item = (Section, usize)> {
        let mut counts = [0; Section::ALL.len()];
        for file in &self.files {
            counts[file.section as usize] += 1;
        }
        Section::ALL.into_iter().filter_map(move |section| {
            let count = counts[section as usize];
            (count > 0 || !section.is_optional()).then_some((section, count))
        })
    }

    pub fn post_categories(&self) -> BTreeMap<&PostCategory, usize> {
        let mut counts = BTreeMap::new();
        for category in self.files.iter().flat_map(|file| &file.post_categories) {
            *counts.entry(category).or_default() += 1;
        }
        counts
    }

    pub fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize().context("无法访问博客目录")?;
        let config = ["_config.yml", "_config.yaml", "_config.json"]
            .into_iter()
            .map(|p| root.join(p))
            .find(|p| p.is_file())
            .context("未找到 Hexo 的 _config.yml 或 _config.json")?;
        inside(&root, &config)?;
        let (data, config_error) =
            match serde_yaml::from_str::<Value>(&fs::read_to_string(&config)?) {
                Ok(data) => (data, None),
                Err(error) => (Value::Null, Some(format!("配置解析失败 · {error}"))),
            };
        let title = data["title"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                root.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
        let source_dir = Path::new(data["source_dir"].as_str().unwrap_or("source"));
        ensure!(valid_relative(source_dir), "source_dir 需位于博客目录内");
        let source = root.join(source_dir);
        inside(&root, &source)?;
        let theme = data["theme"].as_str().unwrap_or("landscape").to_string();
        ensure!(
            Path::new(&theme)
                .file_name()
                .is_some_and(|f| f == theme.as_str()),
            "主题名称无效"
        );
        let theme_path = [
            root.join("themes").join(&theme),
            root.join(format!("node_modules/hexo-theme-{theme}")),
            root.parent()
                .unwrap_or(&root)
                .join(format!("hexo-theme-{theme}")),
        ]
        .into_iter()
        .find(|p| p.join("layout").is_dir());
        let use_actions = fs::read_dir(root.join(".github/workflows"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| fs::read_to_string(entry.path()).ok())
            .any(|s| s.contains("push:") && s.to_lowercase().contains("hexo"));
        let mut blog = Self {
            root,
            config,
            source,
            theme,
            theme_path,
            title,
            config_error,
            use_actions,
            files: vec![],
            templates: vec![],
            pattern: data["new_post_name"]
                .as_str()
                .unwrap_or(":title.md")
                .to_string(),
            case: data["filename_case"].as_i64().unwrap_or_default(),
            assets: data["post_asset_folder"].as_bool().unwrap_or(false),
        };
        blog.scan(&blog.root.clone(), Section::Config, false, false)?;
        blog.scan(&blog.source.clone(), Section::Pages, true, false)?;
        blog.scan(
            &blog.root.join("scaffolds"),
            Section::Templates,
            true,
            false,
        )?;
        if let Some(theme) = blog.theme_path.clone() {
            let readonly = !theme.canonicalize()?.starts_with(blog.root.join("themes"));
            blog.scan(&theme, Section::Templates, true, readonly)?;
        }
        let has_album_pages = blog.has_album_pages();
        for entry in &mut blog.files {
            if entry.detected.is_some()
                && let Ok(text) = fs::read_to_string(&entry.path)
            {
                entry.detect_data(&text, has_album_pages);
                entry.classify(None);
            }
        }
        blog.templates.sort();
        blog.files
            .sort_by(|a, b| b.date.cmp(&a.date).then(a.label.cmp(&b.label)));
        Ok(blog)
    }

    fn has_album_pages(&self) -> bool {
        self.files
            .iter()
            .any(|entry| entry.section == Section::Albums && entry.previewable())
    }

    fn scan(
        &mut self,
        dir: &Path,
        section: Section,
        recursive: bool,
        readonly: bool,
    ) -> Result<()> {
        if !dir.is_dir() {
            return Ok(());
        }
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            let kind = item.file_type()?;
            let name = item.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "node_modules" || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() && recursive {
                self.scan(&path, section, true, readonly)?;
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let ext = extension(&path);
            let md = matches!(ext.as_str(), "md" | "markdown" | "mdown");
            let config = matches!(ext.as_str(), "yml" | "yaml" | "json" | "toml");
            if (!md
                && !config
                && !matches!(
                    ext.as_str(),
                    "html"
                        | "htm"
                        | "pug"
                        | "ejs"
                        | "njk"
                        | "swig"
                        | "styl"
                        | "js"
                        | "mjs"
                        | "cjs"
                        | "css"
                        | "scss"
                        | "less"
                        | "txt"
                        | "xml"
                        | "hbs"
                ))
                || matches!(name.as_str(), "db.json" | "package-lock.json")
            {
                continue;
            }
            let group = match section {
                Section::Pages if md && path.starts_with(self.source.join("_posts")) => {
                    Section::Posts
                }
                Section::Pages if md && path.starts_with(self.source.join("_drafts")) => {
                    Section::Drafts
                }
                Section::Pages if !md && !matches!(ext.as_str(), "html" | "htm") => Section::Config,
                Section::Pages
                    if path.starts_with(self.source.join("gallery"))
                        && path.with_extension("") != self.source.join("gallery/index") =>
                {
                    Section::Albums
                }
                Section::Pages
                    if path.starts_with(self.source.join("footprint"))
                        || path.starts_with(self.source.join("footprints")) =>
                {
                    Section::Footprints
                }
                Section::Templates if config => Section::Config,
                Section::Templates if md && dir == self.root.join("scaffolds") => {
                    self.templates.push(name.clone());
                    Section::Templates
                }
                Section::Templates => continue,
                _ => section,
            };
            let label = path
                .strip_prefix(&self.root)
                .unwrap_or_else(|_| {
                    path.strip_prefix(self.root.parent().unwrap())
                        .unwrap_or(&path)
                })
                .to_string_lossy()
                .replace('\\', "/");
            let detected = (group == Section::Config
                && config
                && !readonly
                && section != Section::Templates
                && (dir != self.root || !name.starts_with("_config.") && name != "package.json"))
                .then_some(Section::Config);
            let mut entry = Entry {
                path,
                label,
                title: name,
                date: String::new(),
                post_categories: BTreeSet::new(),
                section: group,
                detected,
                readonly,
            };
            if entry.previewable() {
                read_metadata(&mut entry);
            }
            self.files.push(entry);
        }
        Ok(())
    }

    pub fn check_config(&self) -> Result<()> {
        if let Some(error) = &self.config_error {
            bail!("{error}");
        }
        Ok(())
    }

    fn managed_file(&self, path: &Path) -> Result<&Entry> {
        let entry = self
            .files
            .iter()
            .find(|entry| entry.path == path)
            .context("文件不在当前博客中")?;
        ensure!(!entry.readonly, "外部主题文件只读");
        ensure!(path != self.config, "博客主配置文件不能删除或重命名");
        inside(&self.root, path)?;
        ensure!(
            path.symlink_metadata()?.is_file(),
            "原文件已移动、删除或替换"
        );
        Ok(entry)
    }

    pub fn rename(&self, path: &Path, name: &str) -> Result<PathBuf> {
        let entry = self.managed_file(path)?;
        let name = name.trim();
        ensure!(
            !name.is_empty()
                && !name.starts_with('.')
                && !name.ends_with('.')
                && !name.contains(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c)),
            "文件名无效"
        );
        let mut target = path.with_file_name(name);
        if target.extension().is_none() {
            target.set_extension(path.extension().unwrap_or_default());
        }
        ensure!(extension(&target) == extension(path), "请保留原文件扩展名");
        self.relocate(
            entry,
            target,
            "重命名",
            matches!(entry.section, Section::Posts | Section::Drafts),
        )
    }

    pub fn move_to(&self, path: &Path, section: Section) -> Result<PathBuf> {
        let entry = self.managed_file(path)?;
        ensure!(
            entry.detected.is_none() && entry.can_move_to(section),
            "文件不能移动到此栏目"
        );
        let current = if entry.section == Section::Footprints
            && path.starts_with(self.source.join("footprints"))
        {
            self.source.join("footprints")
        } else {
            self.source
                .join(entry.section.document_directory().unwrap())
        };
        let relative = path.strip_prefix(&current)?;
        ensure!(valid_relative(relative), "文件路径无效");
        if section == Section::Albums {
            ensure!(
                relative.with_extension("") != Path::new("index"),
                "相册首页属于页面栏目"
            );
        }
        if section == Section::Pages {
            ensure!(
                !matches!(
                    relative
                        .components()
                        .next()
                        .and_then(|c| c.as_os_str().to_str()),
                    Some("_posts" | "_drafts" | "_data" | "gallery" | "footprint" | "footprints")
                ),
                "目标路径属于其他栏目"
            );
            let mut page = entry.clone();
            page.section = Section::Pages;
            read_metadata(&mut page);
            ensure!(page.section == Section::Pages, "此文件会被识别为模板");
        }
        let target = self
            .source
            .join(section.document_directory().unwrap())
            .join(relative);
        inside(&self.root, &target)?;
        fs::create_dir_all(target.parent().unwrap())?;
        self.relocate(entry, target, "移动", true)
    }

    fn relocate(
        &self,
        entry: &Entry,
        target: PathBuf,
        operation: &str,
        with_assets: bool,
    ) -> Result<PathBuf> {
        let path = entry.path.as_path();
        if target == path {
            return Ok(target);
        }
        inside(&self.root, &target)?;
        let case_only = target.symlink_metadata().is_ok_and(|meta| meta.is_file())
            && target.canonicalize()? == path.canonicalize()?;
        let assets = path.with_extension("");
        let target_assets = target.with_extension("");
        let move_assets = with_assets && assets.is_dir() && assets != target_assets;
        if move_assets {
            inside(&self.root, &assets)?;
            inside(&self.root, &target_assets)?;
            ensure!(
                target_assets.symlink_metadata().is_err()
                    || case_only && target_assets.canonicalize()? == assets.canonicalize()?,
                "同名文章资源目录已存在"
            );
        }
        if !case_only {
            fs::hard_link(path, &target)
                .with_context(|| format!("无法{operation}，请检查是否重名或没有写入权限"))?;
        }
        if move_assets && let Err(error) = fs::rename(&assets, &target_assets) {
            if !case_only {
                let _ = fs::remove_file(&target);
            }
            return Err(error).with_context(|| format!("无法{operation}文章资源目录"));
        }
        let result = if case_only {
            fs::rename(path, &target)
        } else {
            fs::remove_file(path)
        };
        if let Err(error) = result {
            if move_assets {
                let _ = fs::rename(&target_assets, &assets);
            }
            if !case_only {
                let _ = fs::remove_file(&target);
            }
            return Err(error).with_context(|| format!("无法{operation}原文件"));
        }
        Ok(target)
    }

    pub fn delete(&self, path: &Path) -> Result<()> {
        self.managed_file(path)?;
        fs::remove_file(path).context("无法删除文件")
    }

    pub fn create(&self, title: &str, slug: &str, template: &str, draft: bool) -> Result<PathBuf> {
        self.check_config()?;
        let title = title.trim();
        ensure!(!title.is_empty(), "请填写文章标题");
        let slug = if slug.trim().is_empty() {
            title
        } else {
            slug.trim()
        };
        let slug = slug
            .trim_end_matches(".md")
            .split(|c: char| c.is_whitespace() || r#"/\:*?"<>|#%"#.contains(c))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let slug = match self.case {
            1 => slug.to_lowercase(),
            2 => slug.to_uppercase(),
            _ => slug,
        };
        ensure!(!slug.is_empty() && !slug.starts_with('.'), "文件名无效");
        let now = Local::now();
        let name = if draft {
            format!("{slug}.md")
        } else {
            self.pattern
                .replace(":year", &now.format("%Y").to_string())
                .replace(":month", &now.format("%m").to_string())
                .replace(":day", &now.format("%d").to_string())
                .replace(":i_month", &now.format("%-m").to_string())
                .replace(":i_day", &now.format("%-d").to_string())
                .replace(":title", &slug)
        };
        ensure!(
            valid_relative(Path::new(&name)) && !name.contains(':'),
            "new_post_name 无效或含有不支持的占位符"
        );
        let mut path = self
            .source
            .join(if draft { "_drafts" } else { "_posts" })
            .join(name);
        if path.extension().is_none() {
            path.set_extension("md");
        }
        let mut text = if template.is_empty() {
            "---\ntitle: {{ title }}\ndate: {{ date }}\ncategories:\ntags:\n---\n".to_owned()
        } else {
            ensure!(self.templates.iter().any(|t| t == template), "模板不存在");
            let scaffold = self.root.join("scaffolds").join(template);
            inside(&self.root, &scaffold)?;
            fs::read_to_string(scaffold)?
        };
        let date = now.format("%Y-%m-%d %H:%M:%S").to_string();
        for (key, value) in [("date", date.as_str()), ("slug", &slug), ("title", title)] {
            let encoded = serde_json::to_string(value)?;
            for token in [format!("{{{{ {key} }}}}"), format!("{{{{{key}}}}}")] {
                text = text
                    .replace(&format!("\"{token}\""), &encoded)
                    .replace(&format!("'{token}'"), &encoded)
                    .replace(&token, if key == "title" { &encoded } else { value });
            }
        }
        if let Some(data) = front_matter(&text)
            && data.is_mapping()
            && let Some(end) = text.find("\n---")
        {
            let newline = if text[..end].ends_with('\r') {
                "\r\n"
            } else {
                "\n"
            };
            let mut fields = String::new();
            if data.get("date").is_none() {
                fields.push_str(&format!("date: {date}{newline}"));
            }
            if data.get("categories").is_none() && data.get("category").is_none() {
                fields.push_str(&format!("categories:{newline}"));
            }
            text.insert_str(end + 1, &fields);
        }
        inside(&self.root, &path)?;
        fs::create_dir_all(path.parent().unwrap())?;
        create_file(&path, format!("{}\n\n", text.trim_end()).as_bytes())?;
        if self.assets {
            fs::create_dir_all(path.with_extension(""))?;
        }
        Ok(path)
    }

    pub fn promote(&self, draft: &Path) -> Result<PathBuf> {
        let name = draft.strip_prefix(self.source.join("_drafts"))?;
        ensure!(valid_relative(name), "草稿路径无效");
        let dest = self.source.join("_posts").join(name);
        inside(&self.root, draft)?;
        inside(&self.root, &dest)?;
        let assets = draft.with_extension("");
        let target = dest.with_extension("");
        ensure!(
            !assets.is_dir() || !target.exists(),
            "同名文章资源目录已存在"
        );
        fs::create_dir_all(dest.parent().unwrap())?;
        create_file(&dest, &fs::read(draft)?)?;
        if assets.is_dir() {
            fs::rename(assets, target)?;
        }
        fs::remove_file(draft)?;
        Ok(dest)
    }
}

fn create_file(path: &Path, data: &[u8]) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(data)?;
    temp.persist_noclobber(path)
        .with_context(|| format!("无法新建 {}，请检查是否重名", path.display()))?;
    Ok(())
}

pub struct Document {
    pub entry: Entry,
    pub saved: String,
    pub dirty: bool,
    bom: bool,
    crlf: bool,
}

impl Document {
    pub fn load(entry: Entry) -> Result<Self> {
        let raw = fs::read_to_string(&entry.path).context("无法读取 UTF-8 文件")?;
        let bom = raw.starts_with('\u{feff}');
        let crlf = raw.contains("\r\n");
        let saved = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        Ok(Self {
            entry,
            saved,
            dirty: false,
            bom,
            crlf,
        })
    }

    fn encode(&self, text: &str) -> String {
        let mut raw = if self.crlf {
            text.replace('\n', "\r\n")
        } else {
            text.to_owned()
        };
        if self.bom {
            raw.insert(0, '\u{feff}');
        }
        raw
    }

    pub fn save(&mut self, blog: &Blog, text: String) -> Result<()> {
        if text == self.saved {
            self.dirty = false;
            return Ok(());
        }
        ensure!(!self.entry.readonly, "外部主题文件只读");
        let path = &self.entry.path;
        inside(&blog.root, path)?;
        ensure!(
            fs::read_to_string(path).context("原文件已移动或删除")? == self.encode(&self.saved),
            "磁盘文件已更改，未覆盖。请复制编辑内容后重新载入"
        );
        let mut temp = NamedTempFile::new_in(path.parent().unwrap())?;
        temp.as_file()
            .set_permissions(path.metadata()?.permissions())?;
        temp.write_all(self.encode(&text).as_bytes())?;
        temp.persist(path)?;
        self.saved = text;
        self.dirty = false;
        if self.entry.detected.is_none()
            && (self.entry.previewable()
                || self.entry.section == Section::Templates
                    && self.entry.path.starts_with(&blog.source))
        {
            read_metadata(&mut self.entry);
        }
        if self.entry.detected.is_some() {
            self.entry.detect_data(&self.saved, blog.has_album_pages());
        }
        Ok(())
    }
}
