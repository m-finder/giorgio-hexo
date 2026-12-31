#![cfg_attr(
    all(windows, not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]

mod blog;
mod browser;
mod changes;
mod preview;
mod runtime;
#[cfg(test)]
mod tests;
mod ui;
mod update;

use anyhow::{Context as _, Result, ensure};
use blog::{Blog, Document, Entry, PostCategory, Section};
use changes::Changes;
use gpui::{actions, prelude::*, *};
use gpui_kit::component::{
    ActiveTheme, Theme, ThemeMode,
    highlighter::{Diagnostic, DiagnosticSeverity},
    input::{CopyLineDown, EditorState, Enter, InputEvent, InputState, Position, Rope, RopeExt},
};
use runtime::{Preview, Publish, PushPlan};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

actions!(
    workbench,
    [
        OpenFolder,
        NewArticle,
        Save,
        TogglePreview,
        Close,
        Quit,
        Escape,
        ToggleSidebar,
        ShowSettings,
        ShowAbout
    ]
);

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum AppIcon {
    Peach,
    Midnight,
    Classic,
    #[default]
    #[serde(other)]
    Mint,
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
struct Preferences {
    dark: Option<bool>,
    app_icon: AppIcon,
    recent: Vec<PathBuf>,
    publication: BTreeMap<PathBuf, Publish>,
    categories: BTreeMap<PathBuf, Section>,
    last_update_check: Option<String>,
    available_update: Option<update::Release>,
}

impl Preferences {
    fn apply_categories(&self, blog: &mut Blog) {
        for file in &mut blog.files {
            file.classify(self.categories.get(&file.path).copied());
        }
    }

    fn file() -> Option<PathBuf> {
        let home = PathBuf::from(env::var_os("HOME").or_else(|| env::var_os("USERPROFILE"))?);
        let base = if cfg!(target_os = "macos") {
            "Library/Application Support/Giorgio Hexo"
        } else {
            ".config/giorgio-hexo"
        };
        Some(home.join(base).join("settings.json"))
    }
    fn load() -> Self {
        Self::file()
            .and_then(|p| fs::read(p).ok())
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default()
    }
    fn store(&self) {
        if let Some(path) = Self::file()
            && let Ok(data) = serde_json::to_vec(self)
        {
            let _ = fs::create_dir_all(path.parent().unwrap());
            let _ = fs::write(path, data);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Popup {
    Publish,
    Category,
}

#[derive(Clone, PartialEq, Eq)]
enum Op {
    Open,
    Recent(usize),
    Home,
    Mode,
    Sidebar,
    Section(Section),
    PostCategory(PostCategory),
    File(usize),
    MoveFile(PathBuf, Section),
    Refresh,
    New,
    Draft(bool),
    Template(usize),
    Create,
    Rename(PathBuf),
    Delete(PathBuf),
    ConfirmFile,
    Cancel,
    Save,
    Preview,
    Back,
    Install,
    Pull,
    Publish,
    CheckFile(Option<usize>, bool),
    Push,
    Menu(Popup),
    Method(Publish),
    Classify(Option<Section>),
    Format(&'static str, &'static str),
    Undo,
    Redo,
    Find,
    Numbers,
    Settings,
    About,
    Quit,
}

struct Composer {
    title: Entity<InputState>,
    slug: Entity<InputState>,
    draft: bool,
    template: Option<usize>,
}

enum FileDialog {
    Rename {
        entry: Entry,
        name: Entity<InputState>,
    },
    Delete(Entry),
}

struct Workspace {
    prefs: Preferences,
    update: update::State,
    focus: FocusHandle,
    blog: Option<Blog>,
    switching_blog: bool,
    branch: Option<String>,
    install_required: bool,
    doc: Option<Document>,
    changes: Changes,
    editor: Entity<EditorState>,
    search: Entity<InputState>,
    composer: Option<Composer>,
    file_dialog: Option<FileDialog>,
    section: Section,
    post_category: Option<PostCategory>,
    sidebar: bool,
    numbers: bool,
    menu: Option<Popup>,
    publish: Publish,
    push_plan: Option<PushPlan>,
    push_scroll: UniformListScrollHandle,
    busy: Option<&'static str>,
    notice: Option<String>,
    autosave: Option<Task<()>>,
    fade: Option<Task<()>>,
    theme_transition: Option<ui::ThemeTransition>,
    preview: Option<Preview>,
    browser: Option<browser::Browser>,
    preview_error: Option<String>,
    preview_load: Option<Task<()>>,
    #[cfg(target_os = "linux")]
    browser_events: Option<Task<()>>,
    words: usize,
    nav_scroll: ScrollHandle,
    scroll: UniformListScrollHandle,
}

impl Workspace {
    fn new(prefs: Preferences, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let main_id = window.window_handle().window_id();
        cx.on_window_closed(move |cx, id| {
            if id == main_id {
                cx.quit();
            }
        })
        .detach();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索标题或文件名"));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.can_close(window, cx))
                .unwrap_or(true)
        });
        cx.observe_window_bounds(window, |this, window, _| {
            if let Some(browser) = &this.browser {
                browser.resize(ui::web_bounds(window));
            }
        })
        .detach();
        let mut this = Self {
            prefs,
            update: update::State::Idle,
            focus,
            blog: None,
            switching_blog: false,
            branch: None,
            install_required: false,
            doc: None,
            changes: Changes::default(),
            editor: cx.new(|cx| EditorState::new(window, cx)),
            search,
            composer: None,
            file_dialog: None,
            section: Section::Posts,
            post_category: None,
            sidebar: true,
            numbers: true,
            menu: None,
            publish: Publish::Hexo,
            push_plan: None,
            push_scroll: UniformListScrollHandle::new(),
            busy: None,
            notice: None,
            autosave: None,
            fade: None,
            theme_transition: None,
            preview: None,
            browser: None,
            preview_error: None,
            preview_load: None,
            #[cfg(target_os = "linux")]
            browser_events: None,
            words: 0,
            nav_scroll: ScrollHandle::new(),
            scroll: UniformListScrollHandle::new(),
        };
        if let Some(path) = env::args_os()
            .nth(1)
            .map(PathBuf::from)
            .or_else(|| this.prefs.recent.first().cloned())
            .filter(|p| p.is_dir())
        {
            this.open(path, window, cx);
        }
        this
    }

    fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy.is_some() || matches!(self.update, update::State::Installing) {
            return false;
        }
        if let Err(err) = self.save(cx) {
            self.error(err, window, cx);
            return false;
        }
        self.close_preview();
        true
    }

    fn error(&self, err: anyhow::Error, window: &mut Window, cx: &mut Context<Self>) {
        let detail = format!("{err:#}");
        drop(window.prompt(
            PromptLevel::Warning,
            "操作未完成",
            Some(&detail),
            &["好"],
            cx,
        ));
    }

    fn notify(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.notice = Some(text.into());
        self.fade = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn background<T: Send + 'static>(
        &mut self,
        label: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) -> Result<()> + 'static,
    ) {
        self.busy = Some(label);
        self.notice = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                if let Err(error) = result.and_then(|value| done(this, value, window, cx)) {
                    this.error(error, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("打开博客".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |this, window, cx| this.open(path, window, cx));
            }
        })
        .detach();
    }

    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.push_plan.is_some() {
            return;
        }
        if let Err(err) = self.save(cx) {
            self.error(err, window, cx);
            return;
        }
        self.background(
            "正在读取博客",
            window,
            cx,
            move || Blog::open(&path),
            |this, blog, window, cx| {
                this.prefs.recent.retain(|p| p != &blog.root);
                this.prefs.recent.insert(0, blog.root.clone());
                this.prefs.recent.truncate(4);
                this.prefs.store();
                this.sidebar = !ui::sidebar_overlay(window);
                this.section = Section::Posts;
                this.post_category = None;
                this.nav_scroll.set_offset(point(px(0.), px(0.)));
                this.search.update(cx, |s, cx| s.set_value("", window, cx));
                this.apply_blog(blog, None, window, cx)
            },
        );
    }

    fn apply_blog(
        &mut self,
        mut blog: Blog,
        selected: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.close_preview();
        self.composer = None;
        self.file_dialog = None;
        self.menu = None;
        self.prefs.apply_categories(&mut blog);
        self.branch = runtime::branch(&blog.root).ok();
        self.install_required = runtime::needs_install(&blog);
        self.publish = self.prefs.publication.get(&blog.root).copied().unwrap_or(
            if blog.use_actions && self.branch.is_some() {
                Publish::Git
            } else {
                Publish::Hexo
            },
        );
        let entry = blog
            .files
            .iter()
            .find(|f| Some(f.path.as_path()) == selected)
            .or_else(|| {
                blog.files
                    .iter()
                    .find(|f| f.path == blog.config && blog.config_error.is_some())
            })
            .or_else(|| {
                blog.files
                    .iter()
                    .find(|f| f.matches(self.section, self.post_category.as_ref(), ""))
            })
            .or_else(|| blog.files.iter().find(|f| f.section == Section::Posts))
            .cloned();
        self.blog = Some(blog);
        self.show_blog(window);
        self.doc = None;
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        if let Some(entry) = entry {
            self.select(entry, window, cx)?;
        } else {
            if self.section.is_optional() {
                self.section = Section::Posts;
            }
            self.post_category = None;
        }
        cx.notify();
        Ok(())
    }

    fn show_blog(&mut self, window: &mut Window) {
        self.switching_blog = false;
        if let Some(blog) = &self.blog {
            window.set_window_title(&format!("{} · Giorgio Hexo", blog.title));
        }
    }

    fn browse(
        &mut self,
        section: Section,
        mut category: Option<PostCategory>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.save(cx)?;
        if let Some(blog) = &self.blog {
            let mut files = blog
                .files
                .iter()
                .filter(|f| f.matches(section, category.as_ref(), ""));
            if let Some(file) = files.next() {
                let single_data = section.is_optional() && files.next().is_none();
                if (matches!(section, Section::Posts | Section::Drafts | Section::Pages)
                    || single_data)
                    && self
                        .doc
                        .as_ref()
                        .is_none_or(|doc| !doc.entry.matches(section, category.as_ref(), ""))
                {
                    self.select(file.clone(), window, cx)?;
                }
            } else {
                self.doc = None;
                self.focus_editor(window, cx);
                category = None;
            }
        }
        self.section = section;
        self.post_category = category;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        Ok(())
    }

    fn select(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.save(cx)?;
        let doc = Document::load(entry)?;
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(doc.entry.language())
                .line_number(self.numbers)
                .soft_wrap(true)
                .default_value(doc.saved.clone())
        });
        check_json(&editor, &doc.saved, cx);
        let baseline = self
            .blog
            .as_ref()
            .and_then(|blog| runtime::head_content(&blog.root, &doc.entry.path));
        self.changes = Changes::new(baseline, &editor, cx);
        cx.subscribe_in(
            &editor,
            window,
            |this, editor, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(doc) = &mut this.doc
                {
                    let value = editor.read(cx).value();
                    check_json(editor, &value, cx);
                    this.words = word_count(&value);
                    doc.dirty = doc.saved != value.as_str();
                    this.changes.update(&value, cx);
                    this.autosave = Some(cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(850))
                            .await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            if let Err(error) = this.save(cx) {
                                this.error(error, window, cx);
                            }
                            cx.notify();
                        });
                    }));
                    cx.notify();
                }
            },
        )
        .detach();
        self.section = doc.entry.section;
        self.post_category
            .take_if(|c| !doc.entry.post_categories.contains(c));
        self.words = word_count(&doc.saved);
        self.editor = editor;
        self.doc = Some(doc);
        self.focus_editor(window, cx);
        cx.notify();
        Ok(())
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.doc.is_some() {
            self.editor.update(cx, |e, cx| e.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
    }

    fn continue_markdown_list(
        &mut self,
        action: &Enter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        if action.secondary
            || action.shift
            || editor.language_name() != "markdown"
            || !editor.is_editable()
            || editor.is_composing()
            || !editor.focus_handle(cx).is_focused(window)
            || editor.selections().len() != 1
        {
            return;
        }
        let Some(edit) = markdown_list_edit(&editor.value(), editor.selected_range()) else {
            return;
        };
        self.editor
            .update(cx, |editor, cx| editor.replace_ranges([edit], window, cx));
        cx.stop_propagation();
    }

    fn save(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let (Some(doc), Some(blog)) = (&mut self.doc, &mut self.blog) else {
            return Ok(());
        };
        if !doc.dirty {
            return Ok(());
        }
        doc.save(blog, self.editor.read(cx).value().to_string())?;
        if doc.entry.path == blog.config {
            *blog = Blog::open(&blog.root)?;
            self.prefs.apply_categories(blog);
            self.install_required = runtime::needs_install(blog);
        } else if let Some(file) = blog
            .files
            .iter_mut()
            .find(|file| file.path == doc.entry.path)
        {
            doc.entry
                .classify(self.prefs.categories.get(&doc.entry.path).copied());
            if self.section == file.section {
                self.section = doc.entry.section;
                self.post_category
                    .take_if(|c| !doc.entry.post_categories.contains(c));
            }
            *file = doc.entry.clone();
        }
        cx.notify();
        Ok(())
    }

    fn new_article(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.save(cx)?;
        let Some(blog) = &self.blog else {
            return Ok(());
        };
        let draft = self.section == Section::Drafts;
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("文章标题"));
        let slug = cx.new(|cx| InputState::new(window, cx).placeholder("文件名，默认使用标题"));
        for input in [&title, &slug] {
            cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.act(Op::Create, window, cx);
                }
            })
            .detach();
        }
        let template = blog
            .templates
            .iter()
            .position(|t| t == if draft { "draft.md" } else { "post.md" });
        title.update(cx, |s, cx| s.focus(window, cx));
        self.composer = Some(Composer {
            title,
            slug,
            draft,
            template,
        });
        Ok(())
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let (Some(form), Some(blog)) = (&self.composer, &self.blog) else {
            return Ok(());
        };
        let path = blog.create(
            &form.title.read(cx).value(),
            &form.slug.read(cx).value(),
            form.template
                .map(|i| blog.templates[i].as_str())
                .unwrap_or_default(),
            form.draft,
        )?;
        let blog = Blog::open(&blog.root)?;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.apply_blog(blog, Some(&path), window, cx)?;
        if ui::sidebar_overlay(window) {
            self.sidebar = false;
        }
        self.editor.update(cx, |e, cx| {
            let end = e.value().len();
            e.set_selected_range(end..end, cx);
        });
        Ok(())
    }

    fn can_move_files(&self) -> bool {
        self.busy.is_none()
            && self.composer.is_none()
            && self.file_dialog.is_none()
            && self.push_plan.is_none()
            && self.preview.is_none()
            && !self.switching_blog
    }

    fn move_file(
        &mut self,
        path: &Path,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if !self.can_move_files() {
            return Ok(());
        }
        self.save(cx)?;
        let Some(blog) = &self.blog else {
            return Ok(());
        };
        let entry = blog
            .files
            .iter()
            .find(|entry| entry.path == path)
            .context("文件不在当前博客中")?
            .clone();
        ensure!(entry.can_move_to(section), "文件不能移动到此栏目");
        if entry.detected.is_some() {
            self.select(entry, window, cx)?;
            self.perform(Op::Classify(Some(section)), window, cx)?;
        } else {
            let target = blog.move_to(path, section)?;
            let root = blog.root.clone();
            self.autosave = None;
            self.doc = None;
            let blog = Blog::open(&root)?;
            self.apply_blog(blog, Some(&target), window, cx)?;
        }
        self.post_category = None;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        self.notify(format!("已移动到{}", section.name()), cx);
        Ok(())
    }

    fn manage_file(
        &mut self,
        path: PathBuf,
        rename: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(blog) = &self.blog else {
            return Ok(());
        };
        let Some(entry) = blog.files.iter().find(|entry| entry.path == path).cloned() else {
            return Ok(());
        };
        ensure!(!entry.readonly, "外部主题文件只读");
        ensure!(entry.path != blog.config, "博客主配置文件不能删除或重命名");
        if self.doc.as_ref().is_none_or(|doc| doc.entry.path != path) {
            self.select(entry, window, cx)?;
        }
        if rename {
            self.save(cx)?;
        }
        let entry = self.doc.as_ref().unwrap().entry.clone();
        self.file_dialog = Some(if rename {
            let filename = entry.path.file_name().unwrap_or_default().to_string_lossy();
            let name = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("新文件名")
                    .default_value(filename.into_owned())
            });
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.act(Op::ConfirmFile, window, cx);
                }
            })
            .detach();
            name.update(cx, |input, cx| {
                input.focus(window, cx);
                input.set_selected_range(0..entry.path.file_stem().unwrap_or_default().len(), cx);
            });
            FileDialog::Rename { entry, name }
        } else {
            window.focus(&self.focus, cx);
            FileDialog::Delete(entry)
        });
        Ok(())
    }

    fn confirm_file(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let Some(form) = &self.file_dialog else {
            return Ok(());
        };
        let (entry, name) = match form {
            FileDialog::Rename { entry, name } => {
                (entry.clone(), Some(name.read(cx).value().to_string()))
            }
            FileDialog::Delete(entry) => (entry.clone(), None),
        };
        if name.is_some() {
            self.save(cx)?;
        }
        let Some(blog) = &self.blog else {
            return Ok(());
        };
        let selected = if let Some(name) = name {
            Some(blog.rename(&entry.path, &name)?)
        } else {
            blog.delete(&entry.path)?;
            None
        };
        if let Some(category) = self.prefs.categories.remove(&entry.path) {
            if let Some(path) = &selected {
                self.prefs.categories.insert(path.clone(), category);
            }
            self.prefs.store();
        }
        self.autosave = None;
        self.doc = None;
        self.changes = Changes::default();
        self.words = 0;
        self.file_dialog = None;
        let blog = Blog::open(&blog.root)?;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.apply_blog(blog, selected.as_deref(), window, cx)?;
        self.notify(
            if selected.is_some() {
                "已重命名"
            } else {
                "已删除文件"
            },
            cx,
        );
        Ok(())
    }

    fn close_preview(&mut self) {
        self.preview_load = None;
        #[cfg(target_os = "linux")]
        {
            self.browser_events = None;
        }
        self.browser = None;
        self.preview_error = None;
        self.preview = None;
    }

    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.save(cx)?;
        let (Some(blog), Some(doc)) = (&self.blog, &self.doc) else {
            return Ok(());
        };
        if !doc.entry.previewable() {
            return Ok(());
        }
        let blog = blog.clone();
        let path = doc.entry.path.clone();
        self.background(
            "正在渲染主题",
            window,
            cx,
            move || Preview::start(&blog, &path),
            |this, session, window, cx| {
                this.preview_load = None;
                this.preview_error = None;
                let loaded = if let Some(browser) = &this.browser {
                    browser.navigate(&session.url)
                } else {
                    let app = cx.to_async();
                    let workspace = cx.weak_entity();
                    let host = window.window_handle();
                    browser::Browser::new(
                        window,
                        &session.url,
                        ui::web_bounds(window),
                        move |message| {
                            let message = message.to_owned();
                            let workspace = workspace.clone();
                            app.spawn(async move |cx| {
                                let _ = host.update(cx, |_, window, cx| {
                                    workspace.update(cx, |this, cx| {
                                        if this.preview.is_none() {
                                            return;
                                        }
                                        match message.as_str() {
                                            "ready" => this.preview_load = None,
                                            "back" => this.act(Op::Back, window, cx),
                                            "refresh" => this.act(Op::Preview, window, cx),
                                            "quit" => this.act(Op::Quit, window, cx),
                                            _ => {
                                                if let Ok(url) = url::Url::parse(&message)
                                                    && matches!(url.scheme(), "http" | "https")
                                                {
                                                    cx.open_url(url.as_str());
                                                }
                                            }
                                        }
                                    })
                                });
                            })
                            .detach();
                        },
                    )
                    .map(|view| this.browser = Some(view))
                };
                if let Err(error) = loaded {
                    this.browser = None;
                    this.preview_error = Some(format!("{error:#}"));
                } else {
                    this.preview_load = Some(cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_secs(30))
                            .await;
                        let _ = this.update_in(cx, |this, _, cx| {
                            #[cfg(target_os = "linux")]
                            {
                                this.browser_events = None;
                            }
                            this.browser = None;
                            this.preview_error = Some("页面加载超时，请重试预览".into());
                            cx.notify();
                        });
                    }));
                }
                #[cfg(target_os = "linux")]
                if this.browser.is_some() {
                    this.browser_events = Some(cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(10))
                                .await;
                            if this.update(cx, |_, _| browser::pump_events()).is_err() {
                                break;
                            }
                        }
                    }));
                }
                this.preview = Some(session);
                Ok(())
            },
        );
        Ok(())
    }

    fn sync(&mut self, op: Op, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.save(cx)?;
        let Some(blog) = self.blog.clone() else {
            return Ok(());
        };
        let entry = self.doc.as_ref().map(|d| d.entry.clone());
        if op == Op::Publish && self.publish == Publish::Git {
            let file = entry.context("请先打开要发布的文件")?;
            self.background(
                "正在读取文件变更",
                window,
                cx,
                move || PushPlan::load(&blog, &file),
                |this, plan, window, cx| {
                    if plan.files.is_empty() && plan.ahead == 0 {
                        this.notify("没有需要推送的变更", cx);
                    } else {
                        window.focus(&this.focus, cx);
                        this.push_scroll = UniformListScrollHandle::new();
                        this.push_plan = Some(plan);
                    }
                    Ok(())
                },
            );
            return Ok(());
        }
        let plan = self.push_plan.take();
        let (label, success) = match op {
            Op::Pull => ("正在拉取更新", "已同步远程更新"),
            Op::Push => ("正在推送", "已推送到远程分支"),
            Op::Publish => ("正在生成并部署", "Hexo 部署完成"),
            Op::Install => ("正在安装依赖", "依赖已安装"),
            _ => ("正在读取博客", "已重新载入"),
        };
        self.background(
            label,
            window,
            cx,
            move || {
                let mut selected = entry.as_ref().map(|e| e.path.clone());
                let result = match op {
                    Op::Pull => runtime::pull(&blog.root),
                    Op::Install => runtime::install(&blog),
                    Op::Publish | Op::Push => {
                        let file = entry.context("请先打开要发布的文件")?;
                        let original = file.path.clone();
                        let outcome = if op == Op::Push {
                            runtime::push(&blog, file, plan.context("请先选择要推送的文件")?)
                        } else {
                            runtime::deploy(&blog, file)
                        };
                        if let Ok(path) = &outcome {
                            selected = Some(path.clone());
                        } else if !original.exists()
                            && let Ok(name) = original.strip_prefix(blog.source.join("_drafts"))
                        {
                            selected = Some(blog.source.join("_posts").join(name));
                        }
                        outcome.map(|_| ())
                    }
                    _ => Ok(()),
                };
                Ok((Blog::open(&blog.root)?, selected, result))
            },
            move |this, (blog, selected, result), window, cx| {
                this.apply_blog(blog, selected.as_deref(), window, cx)?;
                result?;
                this.notify(success, cx);
                Ok(())
            },
        );
        Ok(())
    }

    fn act(&mut self, op: Op, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() && !matches!(op, Op::Mode | Op::About | Op::Settings) {
            return;
        }
        if self.push_plan.is_some()
            && !matches!(op, Op::CheckFile(..) | Op::Push | Op::Cancel | Op::Quit)
        {
            return;
        }
        if self.file_dialog.is_some()
            && !matches!(
                op,
                Op::ConfirmFile | Op::Cancel | Op::Quit | Op::Mode | Op::Settings | Op::About
            )
        {
            return;
        }
        if self.switching_blog
            && !matches!(
                op,
                Op::Open
                    | Op::Recent(_)
                    | Op::Back
                    | Op::Cancel
                    | Op::Mode
                    | Op::Settings
                    | Op::About
                    | Op::Quit
            )
        {
            return;
        }
        if self.preview.is_some()
            && !matches!(
                op,
                Op::Back | Op::Preview | Op::Cancel | Op::About | Op::Quit
            )
        {
            return;
        }
        if !matches!(op, Op::Menu(_)) {
            self.menu = None;
        }
        if let Err(error) = self.perform(op, window, cx) {
            self.error(error, window, cx);
        }
        cx.notify();
    }

    fn perform(&mut self, op: Op, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        use gpui_kit::component::input;
        match op {
            Op::Open => self.pick(window, cx),
            Op::Recent(i) => self.open(self.prefs.recent[i].clone(), window, cx),
            Op::Home => {
                self.save(cx)?;
                self.switching_blog = true;
                self.notice = None;
                window.set_window_title("Giorgio Hexo");
                window.focus(&self.focus, cx);
            }
            Op::Mode => {
                let dark = !cx.theme().is_dark();
                self.theme_transition = ui::ThemeTransition::capture(window, cx);
                Theme::change(
                    if dark {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    Some(window),
                    cx,
                );
                ui::editor_palette(cx);
                self.changes.recolor(cx);
                self.prefs.dark = Some(dark);
                self.prefs.store();
            }
            Op::Sidebar => {
                self.sidebar = !self.sidebar;
                if !self.sidebar {
                    self.focus_editor(window, cx);
                }
            }
            Op::Section(section) => self.browse(section, None, window, cx)?,
            Op::PostCategory(category) => {
                self.browse(Section::Posts, Some(category), window, cx)?
            }
            Op::File(i) => {
                if let Some(blog) = &self.blog
                    && let Some(file) = blog.files.get(i)
                {
                    self.select(file.clone(), window, cx)?;
                    if ui::sidebar_overlay(window) {
                        self.sidebar = false;
                    }
                }
            }
            Op::MoveFile(path, section) => self.move_file(&path, section, window, cx)?,
            Op::New => self.new_article(window, cx)?,
            Op::Draft(draft) => {
                if let (Some(form), Some(blog)) = (&mut self.composer, &self.blog) {
                    form.draft = draft;
                    form.template = blog
                        .templates
                        .iter()
                        .position(|t| t == if draft { "draft.md" } else { "post.md" });
                }
            }
            Op::Template(i) => {
                if let Some(form) = &mut self.composer {
                    form.template = Some(i);
                }
            }
            Op::Create => self.create(window, cx)?,
            Op::Rename(path) => self.manage_file(path, true, window, cx)?,
            Op::Delete(path) => self.manage_file(path, false, window, cx)?,
            Op::ConfirmFile => self.confirm_file(window, cx)?,
            Op::Back | Op::Cancel => {
                if self.switching_blog {
                    self.show_blog(window);
                }
                self.close_preview();
                self.composer = None;
                self.file_dialog = None;
                self.push_plan = None;
                self.focus_editor(window, cx);
            }
            Op::Save => {
                self.save(cx)?;
                self.notify("已保存", cx);
            }
            Op::Preview => self.preview(window, cx)?,
            Op::CheckFile(index, selected) => {
                if let Some(plan) = &mut self.push_plan {
                    if let Some(i) = index {
                        plan.files[i].selected = selected;
                    } else {
                        for file in &mut plan.files {
                            file.selected = selected;
                        }
                    }
                }
            }
            Op::Push if !self.push_plan.as_ref().is_some_and(PushPlan::can_push) => (),
            Op::Install | Op::Pull | Op::Publish | Op::Push | Op::Refresh => {
                self.sync(op, window, cx)?
            }
            Op::Menu(menu) => self.menu = (self.menu != Some(menu)).then_some(menu),
            Op::Classify(choice) => {
                if let (Some(blog), Some(doc)) = (&mut self.blog, &mut self.doc)
                    && doc.entry.detected.is_some()
                {
                    let path = &doc.entry.path;
                    if let Some(category) = choice {
                        self.prefs.categories.insert(path.clone(), category);
                    } else {
                        self.prefs.categories.remove(path);
                    }
                    self.prefs.store();
                    self.prefs.apply_categories(blog);
                    doc.entry.classify(choice);
                    self.section = doc.entry.section;
                    self.search.update(cx, |s, cx| s.set_value("", window, cx));
                    self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
                }
            }
            Op::Method(mode) => {
                if let Some(blog) = &self.blog {
                    self.publish = mode;
                    self.prefs.publication.insert(blog.root.clone(), mode);
                    self.prefs.store();
                }
            }
            Op::Format(left, right) => {
                ensure!(
                    self.doc.as_ref().is_some_and(|d| !d.entry.readonly),
                    "文件只读"
                );
                self.editor.update(cx, |state, cx| {
                    let range = state.selected_range();
                    let value = state.selected_value();
                    let start = range.start + left.len();
                    state.replace_ranges([(range, format!("{left}{value}{right}"))], window, cx);
                    state.set_selected_range(start..start + value.len(), cx);
                    state.focus(window, cx);
                });
            }
            Op::Find | Op::Undo | Op::Redo => {
                self.focus_editor(window, cx);
                let action: Box<dyn Action> = match op {
                    Op::Find => Box::new(input::Search),
                    Op::Undo => Box::new(input::Undo),
                    _ => Box::new(input::Redo),
                };
                window.dispatch_action(action, cx);
            }
            Op::Numbers => {
                self.numbers = !self.numbers;
                self.editor
                    .update(cx, |e, cx| e.set_line_number(self.numbers, window, cx));
            }
            Op::Settings => ui::open_settings(window, cx),
            Op::About => ui::open_about(window, cx),
            Op::Quit => {
                if self.can_close(window, cx) {
                    window.remove_window();
                }
            }
        }
        Ok(())
    }
}

fn markdown_list_edit(
    text: &str,
    range: std::ops::Range<usize>,
) -> Option<(std::ops::Range<usize>, String)> {
    if !range.is_empty() {
        return None;
    }
    let before = text.get(..range.start)?;
    let line_start = before.rfind('\n').map_or(0, |offset| offset + 1);
    let line = text[line_start..]
        .split('\n')
        .next()?
        .trim_end_matches('\r');
    let item = line.trim_start_matches([' ', '\t']);
    if !matches!(item.as_bytes().first(), Some(b'-' | b'*')) {
        return None;
    }
    let mut body = item[1..].trim_start_matches([' ', '\t']);
    if body.len() == item.len() - 1 {
        return None;
    }
    let marker_offset = line_start + line.len() - item.len();
    let mut prefix_end = marker_offset + 2;
    let mut prefix = line[..line.len() - body.len()].to_string();
    if body
        .get(..3)
        .is_some_and(|marker| matches!(marker, "[ ]" | "[x]" | "[X]"))
        && body[3..]
            .chars()
            .next()
            .is_none_or(|ch| matches!(ch, ' ' | '\t'))
    {
        prefix_end = line_start + line.len() - body.len() + 3;
        body = body[3..].trim_start_matches([' ', '\t']);
        prefix.push_str("[ ] ");
    }
    if range.start < prefix_end
        || (!body.trim().is_empty() && range.start < line_start + line.len() - body.len())
    {
        return None;
    }
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.frontmatter = true;
    let mut source = std::borrow::Cow::Borrowed(text);
    if body.trim().is_empty() {
        source.to_mut().insert(line_start + line.len(), 'x');
    }
    let tree = markdown::to_mdast(&source, &options).ok()?;
    let mut nodes = vec![&tree];
    while let Some(node) = nodes.pop() {
        if matches!(node, markdown::mdast::Node::ListItem(_))
            && node
                .position()
                .is_some_and(|position| position.start.offset == marker_offset)
        {
            return Some(if body.trim().is_empty() {
                (line_start..line_start + line.len(), String::new())
            } else {
                let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
                (range, format!("{newline}{prefix}"))
            });
        }
        if let Some(children) = node.children() {
            nodes.extend(children);
        }
    }
    None
}

fn check_json(editor: &Entity<EditorState>, text: &str, cx: &mut App) {
    let state = editor.read(cx);
    if state.language_name() != "json" {
        return;
    }
    let error = json_diagnostic(text, state.text());
    editor.update(cx, |state, cx| {
        state.clear_diagnostic_popover(cx);
        if let Some(diagnostics) = state.diagnostics_mut() {
            diagnostics.clear();
            diagnostics.extend(error);
        }
        cx.notify();
    });
}

fn json_diagnostic(text: &str, rope: &Rope) -> Option<Diagnostic> {
    let error = serde_json::from_str::<serde::de::IgnoredAny>(text).err()?;
    let mut offset = if error.is_eof() {
        text.trim_end().len().saturating_sub(1)
    } else {
        rope.line_start_offset(error.line().saturating_sub(1)) + error.column().saturating_sub(1)
    };
    let detail = error.to_string();
    let message = match detail.split(" at line ").next()? {
        "key must be a string" | "expected value"
            if matches!(text.as_bytes().get(offset), Some(b'}' | b']'))
                && let Some(prefix) = text[..offset].trim_end().strip_suffix(',') =>
        {
            offset = prefix.len();
            "末尾有多余的逗号"
        }
        "key must be a string" => "键名需要用双引号包裹",
        "expected `:`" => "键名后缺少冒号",
        "expected `,` or `}`" => "缺少逗号或 }",
        "expected `,` or `]`" => "缺少逗号或 ]",
        "trailing characters" => "JSON 结尾有多余的内容",
        "EOF while parsing an object" => "对象缺少 }",
        "EOF while parsing a list" => "数组缺少 ]",
        "EOF while parsing a string" => "字符串缺少结束双引号",
        "expected value" | "EOF while parsing a value" => "缺少有效的 JSON 值",
        "expected ident" => "应为 true、false 或 null",
        "invalid escape" => "无效的转义字符",
        "invalid number" => "数字格式错误",
        _ => "JSON 格式错误",
    };
    let start = rope.offset_to_position(text.floor_char_boundary(offset));
    let end = Position::new(start.line, start.character + 1);
    let message = format!(
        "行 {} 列 {} · {message}",
        start.line + 1,
        start.character + 1
    );
    Some(Diagnostic::new(start..end, message).with_severity(DiagnosticSeverity::Error))
}

fn word_count(text: &str) -> usize {
    let body = text
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---"))
        .map_or(text, |(_, body)| body);
    let mut count = 0;
    let mut word = false;
    for ch in body.chars() {
        let ascii = ch.is_ascii_alphanumeric();
        if ch.is_alphanumeric() && !(ascii && word) {
            count += 1;
        }
        word = ascii;
    }
    count
}

fn editor_bindings() -> [KeyBinding; 2] {
    ["cmd-d", "ctrl-d"]
        .map(|key| KeyBinding::new(key, CopyLineDown, Some("Input && mode == editor")))
}

fn app_bindings() -> [KeyBinding; 9] {
    let mac = cfg!(target_os = "macos");
    [
        KeyBinding::new(if mac { "cmd-," } else { "ctrl-," }, ShowSettings, None),
        KeyBinding::new(if mac { "cmd-o" } else { "ctrl-o" }, OpenFolder, None),
        KeyBinding::new(if mac { "cmd-n" } else { "ctrl-n" }, NewArticle, None),
        KeyBinding::new(if mac { "cmd-s" } else { "ctrl-s" }, Save, None),
        KeyBinding::new(
            if mac { "cmd-enter" } else { "ctrl-enter" },
            TogglePreview,
            None,
        ),
        KeyBinding::new(if mac { "cmd-b" } else { "ctrl-b" }, ToggleSidebar, None),
        KeyBinding::new(if mac { "cmd-w" } else { "ctrl-w" }, Close, None),
        KeyBinding::new(if mac { "cmd-q" } else { "ctrl-q" }, Quit, None),
        KeyBinding::new("escape", Escape, None),
    ]
}

fn init_editor_languages() {
    use gpui_kit::component::highlighter::LanguageRegistry;

    let registry = LanguageRegistry::singleton();
    let mut php = registry.language("php").expect("PHP grammar is enabled");
    php.language = Some(tree_sitter_php::LANGUAGE_PHP_ONLY.into());
    php.injections = SharedString::default();
    registry.register("php", &php);
    for (alias, language) in [("shell", "bash"), ("vue", "html")] {
        let grammar = registry
            .language(language)
            .expect("editor grammar is enabled");
        registry.register(alias, &grammar);
    }
}

fn main() {
    browser::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            init_editor_languages();
            let prefs = Preferences::load();
            if let Some(dark) = prefs.dark {
                Theme::change(
                    if dark {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    None,
                    cx,
                );
            } else {
                Theme::sync_system_appearance(None, cx);
            }
            ui::editor_palette(cx);
            cx.set_app_identity("app.giorgio.hexo", "Giorgio Hexo");
            #[cfg(target_os = "macos")]
            prefs.app_icon.set_dock_icon();
            cx.set_menus([
                Menu::new("Giorgio Hexo").items([
                    MenuItem::action("关于 Giorgio Hexo", ShowAbout),
                    MenuItem::separator(),
                    MenuItem::action("设置…", ShowSettings),
                    MenuItem::separator(),
                    MenuItem::action("退出 Giorgio Hexo", Quit),
                ]),
                Menu::new("文件").items([
                    MenuItem::action("打开博客目录…", OpenFolder),
                    MenuItem::action("新建文章…", NewArticle),
                    MenuItem::action("保存", Save),
                ]),
                Menu::new("显示").items([
                    MenuItem::action("切换侧边栏", ToggleSidebar),
                    MenuItem::action("切换主题预览", TogglePreview),
                ]),
            ]);
            cx.bind_keys(app_bindings());
            cx.bind_keys(editor_bindings());
            let bounds = Bounds::centered(None, size(px(1180.), px(780.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(360.), px(480.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Giorgio Hexo".into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    traffic_light_position: Some(point(px(17.), px(20.))),
                }),
                app_owns_titlebar_drag: true,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    let mut workspace = Workspace::new(prefs, window, cx);
                    workspace.schedule_updates(cx);
                    workspace
                })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
