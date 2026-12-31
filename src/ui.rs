use super::*;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{
    assets::IconName as I,
    component::{
        Icon,
        checkbox::Checkbox,
        input::{Editor, GutterStyle, Input},
        menu::{ContextMenuExt, PopupMenuItem},
        tooltip::Tooltip,
    },
};

const TOP: f32 = 54.;

pub(super) fn sidebar_overlay(window: &Window) -> bool {
    window.viewport_size().width < px(730.)
}

pub fn web_bounds(window: &Window) -> wry::Rect {
    let size = window.viewport_size();
    let scale = f64::from(window.scale_factor());
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(0., f64::from(TOP))
            .to_physical::<i32>(scale)
            .into(),
        size: wry::dpi::LogicalSize::new(
            f32::from(size.width).max(1.),
            (f32::from(size.height) - TOP).max(1.),
        )
        .to_physical::<u32>(scale)
        .into(),
    }
}

#[derive(Clone, Copy)]
struct Colors {
    dark: bool,
    paper: Hsla,
    side: Hsla,
    text: Hsla,
    muted: Hsla,
    faint: Hsla,
    line: Hsla,
    hover: Hsla,
    selected: Hsla,
    accent: Hsla,
    blue: Hsla,
}

impl Colors {
    fn new(cx: &App) -> Self {
        let dark = cx.theme().is_dark();
        let color = |light, night| Hsla::from(rgb(if dark { night } else { light }));
        Self {
            dark,
            paper: color(0xffffff, 0x1b1e24),
            side: color(0xf5f7fa, 0x15181e),
            text: color(0x202733, 0xe5e9f1),
            muted: color(0x5d687a, 0xaeb7c7),
            faint: color(0x7d889a, 0x8995a9),
            line: color(0xe2e6ed, 0x30353d),
            hover: color(0xe9edf4, 0x2a303a),
            selected: color(0xdfeaff, 0x243854),
            accent: color(0x245dc5, 0x86b6ff),
            blue: color(0x306be1, 0x356fda),
        }
    }
}

fn row() -> Div {
    div().flex().items_center()
}
pub fn editor_palette(cx: &mut App) {
    let p = Colors::new(cx);
    Theme::update(cx, |theme| {
        let style = &mut std::sync::Arc::make_mut(&mut theme.highlight_theme).style;
        style.editor_background = Some(p.paper);
        style.editor_gutter_background = Some(p.paper);
        style.editor_active_line = Some(p.side);
        style.syntax.string = serde_json::from_value(
            serde_json::json!({"color":if p.dark {"#87c9b5"}else{"#217568"}}),
        )
        .ok();
        style.syntax.title = serde_json::from_value(
            serde_json::json!({"color":if p.dark {"#91b9ff"}else{"#295cb7"},"font_weight":600}),
        )
        .ok();
    });
}
fn col() -> Div {
    div().flex().flex_col()
}
fn space() -> Div {
    div().flex_1().min_w_0()
}
fn sep(p: Colors) -> Div {
    div().mx(px(6.)).w(px(1.)).h(px(16.)).bg(p.line)
}
fn icon(name: I, size: f32) -> Icon {
    Icon::new(name).size(px(size))
}

impl AppIcon {
    const OPTIONS: [(Self, &'static str); 4] = [
        (Self::Mint, "薄荷"),
        (Self::Peach, "蜜桃"),
        (Self::Midnight, "星夜"),
        (Self::Classic, "经典"),
    ];

    fn png(self) -> &'static [u8] {
        match self {
            Self::Mint => include_bytes!("../assets/hexo-mint.png"),
            Self::Peach => include_bytes!("../assets/hexo-peach.png"),
            Self::Midnight => include_bytes!("../assets/hexo-midnight.png"),
            Self::Classic => include_bytes!("../assets/hexo-classic.png"),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn set_dock_icon(self) {
        use objc2_app_kit::{NSApp, NSImage};
        use objc2_foundation::{MainThreadMarker, NSData};

        if let Some(main) = MainThreadMarker::new()
            && let Some(icon) = NSImage::initWithData(main.alloc(), &NSData::with_bytes(self.png()))
        {
            unsafe { NSApp(main).setApplicationIconImage(Some(&icon)) };
        }
    }

    fn logo(self, size: f32) -> impl IntoElement {
        img(move |window: &mut Window, cx: &mut App| {
            let pixels = (size * window.scale_factor()).round() as u32;
            window.use_asset::<Self>(&(self, pixels), cx)
        })
        .size(px(size))
        .flex_shrink_0()
    }
}

impl Asset for AppIcon {
    type Source = (Self, u32);
    type Output = Result<std::sync::Arc<RenderImage>, ImageCacheError>;

    fn load(
        (icon, pixels): Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let png = icon.png();
        async move {
            let mut frame = image::load_from_memory(png)?
                .thumbnail(pixels, pixels)
                .into_rgba8();
            for pixel in frame.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Ok(RenderImage::new([image::Frame::new(frame)]).into())
        }
    }
}

struct SettingsWindow {
    focus: FocusHandle,
    parent: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

pub(super) fn open_settings(window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(handle) = cx
        .windows()
        .into_iter()
        .find_map(|w| w.downcast::<SettingsWindow>())
    {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let parent = window.window_handle();
    let workspace = cx.entity();
    let display_id = window.display(cx).map(|d| d.id());
    let bounds = Bounds::centered(display_id, size(px(400.), px(270.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        titlebar: Some(TitlebarOptions {
            title: Some("设置".into()),
            ..Default::default()
        }),
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
            SettingsWindow {
                focus,
                parent,
                workspace,
            }
        })
    })
    .detach_and_log_err(cx);
}

impl SettingsWindow {
    fn updates(&self, window: &Window, p: Colors, cx: &App) -> Div {
        use gpui_kit::component::{
            Disableable,
            button::{Button, ButtonVariants},
        };
        use update::State;

        let workspace = self.workspace.read(cx);
        let state = &workspace.update;
        let release = workspace.prefs.available_update.as_ref();
        let (status, color) = match state {
            State::Idle => match release {
                Some(release) => (format!("发现新版本 {}", release.version()), p.accent),
                None => ("今日已检查".into(), p.muted),
            },
            State::Checking => ("正在检查更新…".into(), p.muted),
            State::Current => ("已是最新版本".into(), p.muted),
            State::Downloading(percent) => (format!("正在下载 {percent}%"), p.accent),
            State::Installing => ("正在安装…".into(), p.accent),
            State::Installed(_) => ("重启后生效".into(), p.accent),
            State::Manual(_, _) => ("已下载，请手动安装".into(), p.accent),
            State::Failed(error) => (error.clone(), cx.theme().danger),
        };
        let mut controls = row().gap(px(6.)).flex_shrink_0();
        if state.can_check() || matches!(state, State::Checking) {
            controls = controls.child(
                Button::new("check-update")
                    .debug_selector(|| "check-update".into())
                    .label("检查更新")
                    .when(release.is_some(), |b| b.ghost())
                    .loading(matches!(state, State::Checking))
                    .on_click(window.listener_for(&self.workspace, |this, _, _, cx| {
                        this.check_updates(true, cx);
                    })),
            );
        }
        let action = Button::new("apply-update").primary();
        controls = match state {
            State::Installed(_) => controls.child(
                action
                    .label("重启应用")
                    .disabled(workspace.busy.is_some())
                    .on_click(window.listener_for(&self.workspace, |this, _, window, cx| {
                        this.restart_updated(window, cx);
                    })),
            ),
            State::Manual(path, reason) => {
                let path = path.clone();
                controls.child(
                    action
                        .label("显示安装包")
                        .tooltip(reason.clone())
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                )
            }
            State::Downloading(_) | State::Installing => {
                controls.child(action.label("更新中").loading(true))
            }
            State::Idle | State::Failed(_) if release.is_some() => controls.child(
                action
                    .debug_selector(|| "install-update".into())
                    .label("下载并安装")
                    .on_click(window.listener_for(&self.workspace, |this, _, _, cx| {
                        this.install_update(cx);
                    })),
            ),
            _ => controls,
        };
        row()
            .mt(px(18.))
            .pt(px(16.))
            .gap(px(8.))
            .border_t_1()
            .border_color(p.line)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .text_size(px(13.))
                    .child(format!("当前版本 {}", update::VERSION))
                    .child(
                        div()
                            .id("update-status")
                            .text_size(px(12.))
                            .text_color(color)
                            .truncate()
                            .child(status.clone())
                            .when(matches!(state, State::Failed(_)), |s| {
                                s.tooltip(move |w, cx| Tooltip::new(status.clone()).build(w, cx))
                            }),
                    ),
            )
            .child(controls)
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::button::{Button, ButtonVariants};

        let p = Colors::new(cx);
        let current = self.workspace.read(cx).prefs.app_icon;
        let size = 68.;
        let choices = AppIcon::OPTIONS.map(|(choice, label)| {
            let selected = choice == current;
            Button::new(label)
                .ghost()
                .toggled(selected)
                .accessibility_label(label)
                .flex_1()
                .p_0()
                .h(px(size + 36.))
                .rounded(px(12.))
                .when(selected, |s| {
                    s.bg(p.selected).border_1().border_color(p.blue)
                })
                .child(
                    col()
                        .items_center()
                        .gap(px(3.))
                        .text_size(px(12.))
                        .text_color(if selected { p.accent } else { p.text })
                        .child(choice.logo(size))
                        .child(
                            row()
                                .gap(px(3.))
                                .when(selected, |s| s.child(icon(I::Check, 13.)))
                                .child(label),
                        ),
                )
                .on_click(
                    window.listener_for(&self.workspace, move |this, _, window, cx| {
                        if this.prefs.app_icon != choice {
                            this.prefs.app_icon = choice;
                            this.prefs.store();
                            #[cfg(target_os = "macos")]
                            choice.set_dock_icon();
                            cx.notify();
                            window.refresh();
                        }
                    }),
                )
        });
        col()
            .size_full()
            .p(px(24.))
            .bg(p.paper)
            .text_color(p.text)
            .track_focus(&self.focus)
            .on_action(|_: &Escape, window, _| window.remove_window())
            .on_action(|_: &Close, window, _| window.remove_window())
            .on_action(|_: &ShowSettings, window, _| window.activate_window())
            .on_action(cx.listener(|this, _: &Quit, _, cx| {
                let _ = this.parent.update(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(Quit), cx)
                });
            }))
            .child(
                div()
                    .mt(px(8.))
                    .mb(px(10.))
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .child("应用图标"),
            )
            .child(row().gap(px(8.)).children(choices))
            .child(self.updates(window, p, cx))
    }
}

fn inset(window: &Window) -> Pixels {
    px(if cfg!(target_os = "macos") && !window.is_fullscreen() {
        84.
    } else {
        12.
    })
}
fn titlebar() -> Div {
    row()
        .h(px(TOP))
        .flex_shrink_0()
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
}
fn clickable(id: impl Into<ElementId>, op: Op, cx: &Context<Workspace>) -> Stateful<Div> {
    row()
        .id(id)
        .cursor_pointer()
        .rounded(px(7.))
        .flex_shrink_0()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| this.act(op.clone(), window, cx)))
}
fn tool(tip: &'static str, glyph: I, op: Op, p: Colors, cx: &Context<Workspace>) -> Stateful<Div> {
    clickable(tip, op, cx)
        .size(px(32.))
        .text_color(p.muted)
        .hover(move |s| s.bg(p.hover).text_color(p.text))
        .active(move |s| s.bg(p.selected))
        .child(icon(glyph, 16.))
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
}
fn shortcut(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}
fn button(
    label: &'static str,
    glyph: I,
    op: Op,
    primary: bool,
    p: Colors,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    clickable(label, op, cx)
        .gap(px(7.))
        .h(px(33.))
        .px(px(12.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .when(primary, |s| {
            s.bg(p.blue)
                .text_color(gpui::white())
                .hover(|s| s.bg(rgb(0x225bca)))
                .active(|s| s.bg(rgb(0x194caf)))
        })
        .when(!primary, |s| {
            s.border_1()
                .border_color(p.line)
                .bg(p.paper)
                .hover(move |s| s.bg(p.hover))
        })
        .child(icon(glyph, 15.))
        .child(label)
}
fn dialog(
    title: &'static str,
    width: f32,
    window: &Window,
    p: Colors,
    cx: &Context<Workspace>,
) -> Div {
    col()
        .w(px(
            (f32::from(window.viewport_size().width) - 36.).min(width)
        ))
        .p(px(22.))
        .gap(px(14.))
        .bg(p.paper)
        .rounded(px(15.))
        .shadow_lg()
        .border_1()
        .border_color(p.line)
        .occlude()
        .child(
            row()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(18.))
                        .child(title),
                )
                .child(space())
                .child(tool("关闭", I::X, Op::Cancel, p, cx)),
        )
}

fn dialog_actions(body: Div, confirm: Stateful<Div>, p: Colors, cx: &Context<Workspace>) -> Div {
    row()
        .absolute()
        .inset_0()
        .occlude()
        .justify_center()
        .bg(rgba(0x0e1b304f))
        .child(
            body.child(
                row()
                    .mt(px(6.))
                    .gap(px(8.))
                    .justify_end()
                    .child(
                        clickable("cancel", Op::Cancel, cx)
                            .px(px(16.))
                            .h(px(33.))
                            .hover(move |s| s.bg(p.hover))
                            .child("取消"),
                    )
                    .child(confirm),
            ),
        )
}

fn mode(p: Colors, cx: &Context<Workspace>) -> Stateful<Div> {
    if p.dark {
        tool("浅色模式", I::Sun, Op::Mode, p, cx)
    } else {
        tool("深色模式", I::Moon, Op::Mode, p, cx)
    }
}

pub(super) struct ThemeTransition {
    previous: std::sync::Arc<RenderImage>,
    started: std::time::Instant,
}

impl ThemeTransition {
    pub(super) fn capture(window: &Window, cx: &App) -> Option<Self> {
        if cx.reduce_motion() {
            return None;
        }
        let mut frame = window.render_to_image().ok()?;
        for [red, _, blue, _] in frame.as_chunks_mut::<4>().0 {
            std::mem::swap(red, blue);
        }
        Some(Self {
            previous: RenderImage::new([image::Frame::new(frame)]).into(),
            started: std::time::Instant::now(),
        })
    }

    fn overlay(&self, dark: bool, progress: f32) -> Canvas<()> {
        let image = self.previous.clone();
        let viewport = image.size(0).map(i32::from);
        let mut strips = theme_strips(viewport, dark, ease_in_out(progress));
        let paint = move |bounds, (), window: &mut Window, _: &mut App| {
            let scale = window.scale_factor();
            let _ = window.paint_layer(|window| {
                strips.try_for_each(|strip| {
                    let clip = strip.map(DevicePixels).to_pixels(scale);
                    window.paint_image(clip, bounds, Corners::default(), image.clone(), 0, false)
                })
            });
        };
        canvas(|_, _, _| (), paint).absolute().inset_0()
    }
}

pub(super) fn theme_strips(
    viewport: Size<i32>,
    dark: bool,
    progress: f32,
) -> impl Iterator<Item = Bounds<i32>> {
    let Size { width, height } = viewport;
    let radius = (width as f32).hypot(height as f32) * progress;
    let inset = move |row: i32| {
        let y = row as f32 + 0.5;
        (radius * radius - y * y).max(0.).sqrt().round() as i32
    };
    let mut start = 0;
    (1..=height).filter_map(move |end| {
        let cut = inset(end - 1);
        if end < height && cut == inset(end) {
            return None;
        }
        let first = std::mem::replace(&mut start, end);
        let origin = if dark {
            point(cut, height - end)
        } else {
            point(0, first)
        };
        (cut < width).then(|| Bounds::new(origin, size(width - cut, end - first)))
    })
}

struct AboutWindow {
    focus: FocusHandle,
    parent: AnyWindowHandle,
}

pub(super) fn about_bounds(
    parent: Bounds<Pixels>,
    screen: Option<Bounds<Pixels>>,
) -> Bounds<Pixels> {
    let mut bounds = Bounds::centered_at(parent.center(), size(px(440.), px(198.)));
    if let Some(area) = screen {
        let limit = area.bottom_right() - Point::from(bounds.size);
        bounds.origin = bounds.origin.min(&limit).max(&area.origin);
    }
    bounds
}

pub fn open_about(window: &Window, cx: &mut App) {
    if let Some(handle) = cx
        .windows()
        .into_iter()
        .find_map(|w| w.downcast::<AboutWindow>())
    {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let parent = window.window_handle();
    let display = window.display(cx);
    let bounds = about_bounds(
        window.bounds(),
        display.as_ref().map(|d| d.visible_bounds()),
    );
    let options = WindowOptions {
        kind: WindowKind::Floating,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display.map(|d| d.id()),
        titlebar: Some(TitlebarOptions {
            appears_transparent: cfg!(target_os = "macos"),
            ..Default::default()
        }),
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            AboutWindow { focus, parent }
        })
    })
    .detach_and_log_err(cx);
}

impl Render for AboutWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        static AVATAR: std::sync::LazyLock<std::sync::Arc<gpui::Image>> =
            std::sync::LazyLock::new(|| {
                std::sync::Arc::new(gpui::Image::from_bytes(
                    ImageFormat::Png,
                    include_bytes!("../assets/about.png").to_vec(),
                ))
            });
        let p = Colors::new(cx);
        let year = chrono::Local::now().format("%Y").to_string();
        let years = if year == "2026" {
            year
        } else {
            format!("2026-{year}")
        };
        col()
            .size_full()
            .items_center()
            .bg(p.paper)
            .text_color(p.text)
            .px(px(16.))
            .pb(px(4.))
            .track_focus(&self.focus)
            .on_action(|_: &Escape, window, _| window.remove_window())
            .on_action(|_: &Close, window, _| window.remove_window())
            .on_action(|_: &ShowAbout, window, _| window.activate_window())
            .on_action(cx.listener(|this, _: &Quit, _, cx| {
                let _ = this.parent.update(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(Quit), cx)
                });
            }))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(div().w_full().h(px(29.)).border_b_1().border_color(p.line))
            .child(img(AVATAR.clone()).size(px(52.)).mt(px(14.)))
            .child(
                div()
                    .mt(px(34.))
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Coding is life, life is fancy."),
            )
            .child(space())
            .child(
                row()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child("© Giorgio Hexo by ")
                    .child(
                        div()
                            .id("author")
                            .text_color(p.accent)
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.open_url("https://github.com/m-finder"))
                            .child("M-finder"),
                    )
                    .child(format!(", {years}")),
            )
    }
}

fn section_label(section: Section) -> &'static str {
    match section {
        Section::Posts => "全部文章",
        _ => section.name(),
    }
}

impl PostCategory {
    fn label(&self) -> &str {
        match self {
            Self::Named(path) => path.last().unwrap(),
            Self::Uncategorized => "未分类",
        }
    }

    fn full_label(&self) -> String {
        match self {
            Self::Named(path) => path.join(" / "),
            Self::Uncategorized => self.label().to_owned(),
        }
    }
}

fn file_detail(file: &Entry) -> String {
    match file.section {
        Section::Drafts => return file.date.clone(),
        Section::Posts => {}
        _ => return file.label.clone(),
    }
    let mut labels = Vec::new();
    let mut paths = file.post_categories.iter().peekable();
    while let Some(category) = paths.next() {
        if let (PostCategory::Named(parent), Some(PostCategory::Named(next))) =
            (category, paths.peek())
            && next.starts_with(parent)
        {
            continue;
        }
        labels.push(category.full_label());
    }
    format!("{}  ·  {}", file.date, labels.join("、"))
}

fn section_icon(section: Section) -> I {
    match section {
        Section::Posts => I::FileText,
        Section::Drafts => I::FilePenLine,
        Section::Pages => I::PanelsTopLeft,
        Section::Moments => I::MessageCircle,
        Section::Links => I::Link2,
        Section::Albums => I::Images,
        Section::Footprints => I::Footprints,
        Section::Config => I::SlidersHorizontal,
        Section::Templates => I::Layers,
    }
}

#[derive(Clone)]
struct DraggedFile {
    entry: Entry,
    width: Pixels,
}

impl Render for DraggedFile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Colors::new(cx);
        row()
            .debug_selector(|| "dragged-file".into())
            .w(self.width)
            .h(px(60.))
            .px(px(12.))
            .gap(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.accent)
            .bg(p.selected)
            .text_color(p.accent)
            .text_size(px(13.))
            .shadow_md()
            .child(icon(section_icon(self.entry.section), 16.))
            .opacity(0.95)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(14.))
                            .child(self.entry.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .child(file_detail(&self.entry)),
                    ),
            )
    }
}

fn file_drop_target(
    item: Stateful<Div>,
    section: Section,
    p: Colors,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    item.can_drop(move |value, _, _| {
        value
            .downcast_ref::<DraggedFile>()
            .is_some_and(|drag| drag.entry.can_move_to(section))
    })
    .drag_over::<DraggedFile>(move |style, _, _, _| {
        style.bg(p.selected).text_color(p.accent).shadow_sm()
    })
    .on_drop(cx.listener(move |this, drag: &DraggedFile, window, cx| {
        this.act(Op::MoveFile(drag.entry.path.clone(), section), window, cx);
    }))
}

impl Workspace {
    fn settings_button(&self, p: Colors, cx: &Context<Self>) -> Stateful<Div> {
        tool("设置", I::Settings, Op::Settings, p, cx)
            .relative()
            .when(self.prefs.available_update.is_some(), |s| {
                s.child(
                    div()
                        .absolute()
                        .top(px(3.))
                        .right(px(3.))
                        .size(px(7.))
                        .rounded_full()
                        .bg(p.blue),
                )
            })
    }

    fn welcome(&self, window: &Window, p: Colors, cx: &Context<Self>) -> Div {
        let width = f32::from(window.viewport_size().width);
        let recent = &self.prefs.recent;
        let compact = window.viewport_size().height < px(650.);
        col()
            .size_full()
            .bg(p.side)
            .child(
                titlebar()
                    .pr(px(16.))
                    .when(self.blog.is_some(), |s| {
                        s.pl(inset(window)).child(
                            button("返回编辑", I::ArrowLeft, Op::Back, false, p, cx)
                                .tooltip(|w, cx| Tooltip::new("返回编辑  Esc").build(w, cx)),
                        )
                    })
                    .child(space())
                    .child(tool("关于", I::Info, Op::About, p, cx))
                    .child(self.settings_button(p, cx))
                    .child(mode(p, cx)),
            )
            .child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .pb(px(if compact { 24. } else { 74. }))
                    .child(self.prefs.app_icon.logo(if compact { 78. } else { 104. }))
                    .child(
                        div()
                            .mt(px(17.))
                            .mb(px(24.))
                            .text_size(px(28.))
                            .font_weight(FontWeight::BOLD)
                            .child("Giorgio Hexo"),
                    )
                    .child(
                        button("打开博客目录", I::FolderOpen, Op::Open, true, p, cx)
                            .h(px(44.))
                            .w(px(210.))
                            .text_size(px(15.))
                            .rounded(px(10.))
                            .shadow_sm(),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .text_color(p.faint)
                            .text_size(px(12.))
                            .child(self.busy.unwrap_or("或将 Hexo 目录拖到此处")),
                    )
                    .when(!recent.is_empty(), |s| {
                        s.child(
                            col()
                                .w(px((width - 60.).min(390.)))
                                .mt(px(if compact { 20. } else { 40. }))
                                .gap(px(4.))
                                .child(
                                    div()
                                        .pl(px(12.))
                                        .mb(px(3.))
                                        .text_size(px(12.))
                                        .text_color(p.faint)
                                        .child("最近打开"),
                                )
                                .children(
                                    recent
                                        .iter()
                                        .take(if compact { 2 } else { 4 })
                                        .enumerate()
                                        .map(|(i, path)| {
                                            clickable(("recent", i), Op::Recent(i), cx)
                                                .w_full()
                                                .h(px(44.))
                                                .px(px(12.))
                                                .gap(px(11.))
                                                .hover(move |s| s.bg(p.hover))
                                                .child(
                                                    icon(I::FolderOpen, 17.).text_color(p.accent),
                                                )
                                                .child(
                                                    div().flex_1().truncate().child(
                                                        path.file_name()
                                                            .unwrap_or_default()
                                                            .to_string_lossy()
                                                            .into_owned(),
                                                    ),
                                                )
                                                .child(
                                                    icon(I::ArrowUpRight, 14.).text_color(p.muted),
                                                )
                                                .tooltip({
                                                    let path = path.display().to_string();
                                                    move |w, cx| {
                                                        Tooltip::new(path.clone()).build(w, cx)
                                                    }
                                                })
                                        }),
                                ),
                        )
                    }),
            )
    }

    fn navigation(
        &self,
        blog: &Blog,
        width: f32,
        compact: bool,
        p: Colors,
        cx: &Context<Self>,
    ) -> Div {
        let categories = blog.post_categories();
        let searching = !self.search.read(cx).value().trim().is_empty();
        let item =
            |id: (&'static str, usize), op, glyph, label: &str, count: usize, active: bool| {
                clickable(id, op, cx)
                    .h(px(34.))
                    .gap(px(9.))
                    .px(px(10.))
                    .text_size(px(13.5))
                    .when(active, |s| {
                        s.bg(p.selected)
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |s| s.hover(move |s| s.bg(p.hover)))
                    .child(icon(glyph, 16.).text_color(if active { p.accent } else { p.muted }))
                    .child(div().flex_1().min_w_0().truncate().child(label.to_owned()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(if active { p.accent } else { p.faint })
                            .child(count.to_string()),
                    )
            };
        let sections = col()
            .flex_shrink_0()
            .mx(px(10.))
            .mt(px(10.))
            .gap(px(1.))
            .when(compact, |s| s.flex_row().flex_wrap().justify_between())
            .children(blog.visible_sections().map(|(section, count)| {
                let i = section as usize;
                let active = section == self.section && self.post_category.is_none() && !searching;
                let target = if compact {
                    clickable(("section", i), Op::Section(section), cx)
                        .w(relative(0.32))
                        .h(px(48.))
                        .flex_col()
                        .gap(px(3.))
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .when(active, |s| s.bg(p.selected).text_color(p.accent))
                        .when(!active, |s| s.hover(move |s| s.bg(p.hover)))
                        .child(icon(section_icon(section), 16.))
                        .child(section.name())
                } else {
                    item(
                        ("section", i),
                        Op::Section(section),
                        section_icon(section),
                        section_label(section),
                        count,
                        active,
                    )
                };
                target
                    .debug_selector(move || format!("section-{}", section.name()))
                    .when(self.can_move_files(), |s| {
                        file_drop_target(s, section, p, cx)
                    })
            }))
            .when(!categories.is_empty(), |s| {
                s.child(
                    div()
                        .when(compact, |s| s.flex_basis(relative(1.)))
                        .mx(px(8.))
                        .mt(px(12.))
                        .pt(px(10.))
                        .pb(px(5.))
                        .border_t_1()
                        .border_color(p.line)
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child("文章分类"),
                )
            });
        let folders = col()
            .id("post-categories")
            .flex_1()
            .min_h_0()
            .track_scroll(&self.nav_scroll)
            .overflow_y_scroll()
            .px(px(10.))
            .gap(px(1.))
            .children(
                categories
                    .into_iter()
                    .enumerate()
                    .map(|(i, (category, count))| {
                        let active = self.post_category.as_ref() == Some(category);
                        let tooltip = category.full_label();
                        let (glyph, depth) = match category {
                            PostCategory::Named(path) => (
                                if active { I::FolderOpen } else { I::Folder },
                                path.len() - 1,
                            ),
                            PostCategory::Uncategorized => (I::Inbox, 0),
                        };
                        item(
                            ("post-category", i),
                            Op::PostCategory(category.clone()),
                            glyph,
                            category.label(),
                            count,
                            active,
                        )
                        .pl(px(10. + depth.min(4) as f32 * 13.))
                        .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx))
                    }),
            );
        col()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .bg(p.side)
            .border_r_1()
            .border_color(p.line)
            .child(
                titlebar()
                    .pr(px(9.))
                    .child(space())
                    .child(tool(
                        shortcut("打开目录  ⌘O", "打开目录  Ctrl+O"),
                        I::FolderOpen,
                        Op::Open,
                        p,
                        cx,
                    ))
                    .child(mode(p, cx)),
            )
            .child(
                clickable("home", Op::Home, cx)
                    .mx(px(9.))
                    .px(px(6.))
                    .h(px(51.))
                    .gap(px(8.))
                    .hover(move |s| s.bg(p.hover))
                    .child(
                        self.prefs
                            .app_icon
                            .logo(if width < 190. { 32. } else { 38. }),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(blog.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.muted)
                                    .truncate()
                                    .child(format!("{} 主题", blog.theme)),
                            ),
                    )
                    .child(icon(I::ChevronsUpDown, 15.).text_color(p.faint))
                    .tooltip(|w, cx| Tooltip::new("切换博客").build(w, cx)),
            )
            .child(sections)
            .child(folders.vertical_scrollbar(&self.nav_scroll))
            .child(
                row()
                    .flex_shrink_0()
                    .h(px(44.))
                    .pl(px(15.))
                    .pr(px(8.))
                    .gap(px(4.))
                    .border_t_1()
                    .border_color(p.line)
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(icon(I::GitBranch, 14.))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .child(self.branch.clone().unwrap_or_else(|| "未关联 Git".into())),
                    )
                    .when(self.branch.is_some(), |s| {
                        s.child(
                            clickable("pull", Op::Pull, cx)
                                .h(px(30.))
                                .px(px(7.))
                                .gap(px(5.))
                                .hover(move |s| s.bg(p.hover))
                                .child(icon(I::ArrowDownToLine, 14.))
                                .when(width >= 190., |s| s.child("拉取"))
                                .tooltip(|w, cx| Tooltip::new("拉取").build(w, cx)),
                        )
                    })
                    .child(self.settings_button(p, cx).w(px(27.)))
                    .child(tool("关于", I::Info, Op::About, p, cx).w(px(27.))),
            )
    }

    fn file_list(&self, blog: &Blog, overlay: bool, p: Colors, cx: &Context<Self>) -> Div {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let matches: Vec<_> = blog
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.matches(self.section, self.post_category.as_ref(), &query))
            .map(|(i, _)| i)
            .collect();
        let count = matches.len();
        let title = if let Some(category) = &self.post_category {
            category.label()
        } else if !query.is_empty() {
            "搜索结果"
        } else {
            section_label(self.section)
        };
        let list = col()
            .flex_1()
            .min_h_0()
            .px(px(10.))
            .when(count == 0, |s| {
                s.child(
                    col()
                        .items_center()
                        .pt(px(26.))
                        .gap(px(9.))
                        .text_color(p.faint)
                        .child(icon(I::Inbox, 23.))
                        .child(if query.is_empty() {
                            "暂无文件"
                        } else {
                            "没有匹配的文件"
                        }),
                )
            })
            .child(
                uniform_list(
                    "documents",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let Some(blog) = &this.blog else {
                            return Vec::new();
                        };
                        range
                            .map(|row_index| this.file_row(blog, matches[row_index], p, cx))
                            .collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            );
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.paper)
            .border_r_1()
            .border_color(p.line)
            .child(
                titlebar()
                    .pl(px(17.))
                    .pr(px(9.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .truncate()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child(title.to_owned()),
                    )
                    .when(!overlay, |s| {
                        s.child(
                            div()
                                .ml(px(8.))
                                .text_size(px(12.))
                                .text_color(p.faint)
                                .child(count.to_string()),
                        )
                    })
                    .child(space())
                    .child(tool("重新载入", I::RefreshCw, Op::Refresh, p, cx))
                    .child(tool(
                        shortcut("新建文章  ⌘N", "新建文章  Ctrl+N"),
                        I::SquarePen,
                        Op::New,
                        p,
                        cx,
                    ))
                    .when(overlay, |s| {
                        s.child(tool("收起侧边栏", I::X, Op::Sidebar, p, cx))
                    }),
            )
            .child(
                row()
                    .mx(px(12.))
                    .mt(px(10.))
                    .mb(px(10.))
                    .h(px(34.))
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .bg(p.side)
                    .border_1()
                    .border_color(p.line)
                    .child(
                        Input::new(&self.search)
                            .prefix(icon(I::Search, 15.).text_color(p.faint))
                            .cleanable(true)
                            .appearance(false)
                            .text_size(px(13.)),
                    ),
            )
            .child(
                col()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .vertical_scrollbar(&self.scroll),
            )
    }

    fn file_row(&self, blog: &Blog, i: usize, p: Colors, cx: &Context<Self>) -> Div {
        let f = &blog.files[i];
        let active = self
            .doc
            .as_ref()
            .is_some_and(|doc| doc.entry.path == f.path);
        let label = f.label.clone();
        let path = f.path.clone();
        let workspace = cx.entity().downgrade();
        let manageable = !f.readonly && f.path != blog.config && self.busy.is_none();
        let item = clickable(("file", i), Op::File(i), cx)
            .debug_selector(|| format!("file-{}", f.label))
            .w_full()
            .h(px(60.))
            .px(px(12.))
            .gap(px(8.))
            .overflow_hidden()
            .when(active, |s| s.bg(p.selected).text_color(p.accent))
            .when(!active, |s| s.hover(move |s| s.bg(p.hover)))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(14.))
                            .child(f.title.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(if active { p.accent } else { p.faint })
                            .child(file_detail(f)),
                    ),
            )
            .when(f.readonly, |s| {
                s.child(icon(I::LockKeyhole, 13.).text_color(p.faint))
            })
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .when(
                self.can_move_files()
                    && Section::ALL
                        .into_iter()
                        .any(|section| f.can_move_to(section)),
                |s| {
                    let scroll = self.scroll.0.borrow().base_handle.clone();
                    s.cursor_move().on_drag(
                        DraggedFile {
                            entry: f.clone(),
                            width: scroll.bounds().size.width,
                        },
                        move |drag, _, _, cx| {
                            cx.new(|_| DraggedFile {
                                width: scroll.bounds().size.width,
                                ..drag.clone()
                            })
                        },
                    )
                },
            )
            .context_menu(move |menu, _, _| {
                if !manageable {
                    return menu;
                }
                [
                    ("重命名", I::PencilLine, Op::Rename(path.clone())),
                    ("删除文件", I::Trash, Op::Delete(path.clone())),
                ]
                .into_iter()
                .fold(menu.min_w(px(154.)), |menu, (label, glyph, op)| {
                    let workspace = workspace.clone();
                    let deleting = matches!(op, Op::Delete(_));
                    menu.item(
                        PopupMenuItem::new(label)
                            .icon(glyph)
                            .when(deleting, |item| item.danger())
                            .on_click(move |_, window, cx| {
                                let _ = workspace
                                    .update(cx, |this, cx| this.act(op.clone(), window, cx));
                            }),
                    )
                })
            })
            .occlude(true);
        div().w_full().h(px(63.)).pb(px(3.)).child(item)
    }

    fn header(&self, window: &Window, width: f32, p: Colors, cx: &Context<Self>) -> Div {
        let mut bar = titlebar()
            .gap(px(7.))
            .px(px(15.))
            .border_b_1()
            .border_color(p.line)
            .when(!self.sidebar, |s| s.pl(inset(window)))
            .child(tool(
                shortcut("侧边栏  ⌘B", "侧边栏  Ctrl+B"),
                if self.sidebar {
                    I::PanelLeftClose
                } else {
                    I::PanelLeftOpen
                },
                Op::Sidebar,
                p,
                cx,
            ));
        let Some(doc) = &self.doc else {
            return bar
                .child(space())
                .child(button("新建文章", I::Plus, Op::New, true, p, cx));
        };
        let entry = &doc.entry;
        let name = entry
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let label = entry.label.clone();
        bar = bar.child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(14.))
                        .truncate()
                        .child(entry.title.clone()),
                )
                .child(
                    div()
                        .text_color(p.faint)
                        .text_size(px(11.5))
                        .truncate()
                        .child(if entry.detected.is_none() && entry.previewable() {
                            name
                        } else {
                            label
                        }),
                ),
        );
        if let Some(text) = self.busy {
            return bar
                .child(gpui_kit::component::spinner::Spinner::new().color(p.accent))
                .child(div().text_size(px(13.)).text_color(p.muted).child(text));
        }
        if width > 610. && !self.sidebar {
            bar = bar.child(mode(p, cx));
        }
        if entry.previewable() {
            bar = if width > 540. {
                bar.child(
                    button("预览", I::Eye, Op::Preview, false, p, cx).tooltip(|w, cx| {
                        Tooltip::new(shortcut("主题预览  ⌘↵", "主题预览  Ctrl+Enter")).build(w, cx)
                    }),
                )
            } else {
                bar.child(tool("预览", I::Eye, Op::Preview, p, cx))
            };
        }
        if entry.readonly {
            return bar.child(icon(I::LockKeyhole, 15.).text_color(p.muted));
        }
        let tip = match self.publish {
            Publish::Hexo => "生成并部署整个站点",
            Publish::Git => "选择文件并推送分支",
        };
        bar.child(
            row()
                .rounded(px(7.))
                .bg(p.blue)
                .h(px(33.))
                .overflow_hidden()
                .flex_shrink_0()
                .text_color(gpui::white())
                .child(
                    clickable("publish", Op::Publish, cx)
                        .h_full()
                        .gap(px(7.))
                        .px(px(12.))
                        .rounded_r_none()
                        .hover(|s| s.bg(rgb(0x235ccc)))
                        .when(width > 450., |s| {
                            s.child(icon(
                                if self.publish == Publish::Git {
                                    I::GitBranch
                                } else {
                                    I::CloudUpload
                                },
                                16.,
                            ))
                        })
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("发布"),
                        )
                        .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx)),
                )
                .child(div().w(px(1.)).h(px(16.)).bg(rgba(0xffffff66)))
                .child(
                    clickable("method", Op::Menu(Popup::Publish), cx)
                        .h_full()
                        .w(px(27.))
                        .rounded_l_none()
                        .hover(|s| s.bg(rgb(0x235ccc)))
                        .child(icon(I::ChevronDown, 14.))
                        .tooltip(|w, cx| Tooltip::new("发布方式").build(w, cx)),
                ),
        )
    }

    fn menu(&self, menu: Popup, p: Colors, cx: &Context<Self>) -> Div {
        let mut card = col()
            .absolute()
            .right(px(14.))
            .rounded(px(11.))
            .bg(p.paper)
            .border_1()
            .border_color(p.line)
            .shadow_lg()
            .p(px(6.))
            .gap(px(2.))
            .occlude();
        if menu == Popup::Category {
            let manual = self
                .doc
                .as_ref()
                .and_then(|doc| self.prefs.categories.get(&doc.entry.path))
                .copied();
            card = card.top(px(94.)).w(px(154.));
            for (i, choice) in std::iter::once(None)
                .chain(Section::DATA.map(Some))
                .enumerate()
            {
                let label = choice.map(Section::name).unwrap_or("自动识别");
                card = card.child(
                    clickable(("category", i), Op::Classify(choice), cx)
                        .w_full()
                        .h(px(33.))
                        .px(px(10.))
                        .gap(px(8.))
                        .hover(move |s| s.bg(p.hover))
                        .child(
                            icon(choice.map(section_icon).unwrap_or(I::RefreshCw), 15.)
                                .text_color(p.muted),
                        )
                        .child(label)
                        .child(space())
                        .when(choice == manual, |s| {
                            s.child(icon(I::Check, 15.).text_color(p.accent))
                        }),
                );
            }
        } else {
            card = card.top(px(48.)).w(px(234.));
            for (kind, glyph, desc) in [
                (Publish::Hexo, I::CloudUpload, "生成并部署整个站点"),
                (Publish::Git, I::GitBranch, "选择文件并推送分支"),
            ] {
                card = card.child(
                    clickable(kind.name(), Op::Method(kind), cx)
                        .w_full()
                        .h(px(55.))
                        .px(px(10.))
                        .gap(px(11.))
                        .hover(move |s| s.bg(p.hover))
                        .child(icon(glyph, 17.).text_color(p.muted))
                        .child(
                            col()
                                .gap(px(3.))
                                .flex_1()
                                .child(div().font_weight(FontWeight::MEDIUM).child(kind.name()))
                                .child(div().text_size(px(11.5)).text_color(p.muted).child(desc)),
                        )
                        .when(self.publish == kind, |s| {
                            s.child(icon(I::Check, 15.).text_color(p.accent))
                        }),
                );
            }
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    cx.notify();
                }),
            )
            .child(card.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
    }

    fn toolbar(&self, md: bool, width: f32, p: Colors, cx: &Context<Self>) -> Div {
        let mut bar = row()
            .px(px(if width < 500. { 8. } else { 17. }))
            .h(px(44.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.line);
        if width > 580. || !md {
            bar = bar
                .child(tool(
                    shortcut("撤销  ⌘Z", "撤销  Ctrl+Z"),
                    I::Undo2,
                    Op::Undo,
                    p,
                    cx,
                ))
                .child(tool(
                    shortcut("重做  ⇧⌘Z", "重做  Ctrl+Shift+Z"),
                    I::Redo2,
                    Op::Redo,
                    p,
                    cx,
                ));
        }
        if md {
            let items = [
                ("二级标题", I::Heading2, "## ", ""),
                ("粗体", I::Bold, "**", "**"),
                ("斜体", I::Italic, "*", "*"),
                ("删除线", I::Strikethrough, "~~", "~~"),
                ("引用", I::Quote, "> ", ""),
                ("无序列表", I::List, "- ", ""),
                ("有序列表", I::ListOrdered, "1. ", ""),
                ("链接", I::Link2, "[", "](https://)"),
                ("图片", I::Image, "![", "](/images/)"),
                ("代码块", I::Code, "```\n", "\n```"),
            ];
            for (i, (tip, glyph, l, r)) in items.into_iter().enumerate() {
                if width < 480. && (i == 3 || i == 6 || i == 8) {
                    continue;
                }
                if width > 580. && [0, 4, 7].contains(&i) {
                    bar = bar.child(sep(p));
                }
                bar = bar.child(tool(tip, glyph, Op::Format(l, r), p, cx));
            }
        }
        bar.child(space())
            .when(width > 500. || !md, |s| {
                s.child(
                    tool("行号", I::ListOrdered, Op::Numbers, p, cx)
                        .when(self.numbers, |s| s.text_color(p.accent)),
                )
            })
            .child(tool(
                shortcut("查找  ⌘F", "查找  Ctrl+F"),
                I::Search,
                Op::Find,
                p,
                cx,
            ))
            .when_some(
                self.doc.as_ref().filter(|d| d.entry.detected.is_some()),
                |s, doc| {
                    s.child(sep(p)).child(
                        clickable("classify", Op::Menu(Popup::Category), cx)
                            .h(px(30.))
                            .px(px(7.))
                            .gap(px(6.))
                            .text_color(p.muted)
                            .hover(move |s| s.bg(p.hover))
                            .child(icon(section_icon(doc.entry.section), 14.))
                            .child(doc.entry.section.name())
                            .child(icon(I::ChevronDown, 13.))
                            .tooltip(|w, cx| Tooltip::new("文件分类").build(w, cx)),
                    )
                },
            )
    }

    fn workspace(
        &self,
        blog: &Blog,
        window: &Window,
        width: f32,
        p: Colors,
        cx: &Context<Self>,
    ) -> Div {
        let mut main = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.paper)
            .child(self.header(window, width, p, cx));
        let Some(doc) = &self.doc else {
            return main.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(15.))
                    .child(self.prefs.app_icon.logo(68.))
                    .child(button("写第一篇文章", I::PencilLine, Op::New, false, p, cx)),
            );
        };
        let md = doc.entry.language() == "markdown";
        main = main.child(self.toolbar(md && !doc.entry.readonly, width, p, cx));
        if let Some(error) = &blog.config_error {
            main = main.child(
                row()
                    .px(px(18.))
                    .h(px(34.))
                    .text_color(rgb(0xc58938))
                    .child(div().truncate().child(error.clone())),
            );
        } else if self.install_required && self.publish == Publish::Hexo {
            main = main.child(
                row()
                    .h(px(40.))
                    .flex_shrink_0()
                    .bg(p.side)
                    .px(px(16.))
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(icon(I::Package, 15.))
                    .child("Hexo 部署需要依赖")
                    .child(space())
                    .child(
                        clickable("install", Op::Install, cx)
                            .px(px(9.))
                            .h(px(28.))
                            .text_color(p.accent)
                            .hover(move |s| s.bg(p.hover))
                            .child("安装依赖"),
                    ),
            );
        }
        let pad = if width < 560. {
            5.
        } else {
            ((width - 930.) / 2.).max(15.)
        };
        let editor = Editor::new(&self.editor)
            .appearance(false)
            .bordered(false)
            .readonly(
                doc.entry.readonly
                    || self.busy.is_some()
                    || self.push_plan.is_some()
                    || self.file_dialog.is_some(),
            )
            .gutter_style(
                GutterStyle::default()
                    .with_gap(px(17.))
                    .with_line_number_font_size(px(12.))
                    .with_line_number_color(p.faint)
                    .with_active_line_number_color(p.accent),
            )
            .h(relative(1.))
            .w_full()
            .text_size(px(if md { 15. } else { 14. }))
            .line_height(px(if md { 26. } else { 23. }))
            .text_color(p.text);
        let lang = match doc.entry.language() {
            "markdown" => "Markdown".into(),
            "javascript" => "JavaScript".into(),
            "text" => doc
                .entry
                .path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase(),
            s => s.to_uppercase(),
        };
        let status = if doc.entry.readonly {
            "只读"
        } else if doc.dirty {
            "正在编辑"
        } else {
            "已保存"
        };
        let state = self.editor.read(cx);
        let pos = state.cursor_position();
        let error = state.diagnostics().and_then(|set| set.iter().next());
        let footer = row()
            .px(px(16.))
            .h(px(34.))
            .gap(px(13.))
            .border_t_1()
            .border_color(p.line)
            .flex_shrink_0()
            .text_size(px(11.5))
            .text_color(p.muted)
            .child(
                row()
                    .gap(px(5.))
                    .child(icon(
                        if doc.entry.readonly {
                            I::LockKeyhole
                        } else if doc.dirty {
                            I::PencilLine
                        } else {
                            I::CheckCheck
                        },
                        14.,
                    ))
                    .child(self.notice.clone().unwrap_or_else(|| status.into())),
            )
            .when(!self.changes.hunks.is_empty(), |s| {
                s.child(
                    div()
                        .id("git-changes")
                        .text_color(p.accent)
                        .child(format!("{} 处改动", self.changes.hunks.len()))
                        .tooltip(|w, cx| {
                            Tooltip::new("对比上次 Git 提交：绿色新增，蓝色修改，红色删除")
                                .build(w, cx)
                        }),
                )
            })
            .child(space().when_some(error, |s, error| {
                s.truncate()
                    .text_color(cx.theme().danger)
                    .child(error.message.clone())
            }))
            .when(width > 560., |s| {
                s.child(format!("行 {}   列 {}", pos.line + 1, pos.character + 1))
            })
            .when(md, |s| s.child(format!("{} 字", self.words)))
            .child(lang)
            .when(width > 470., |s| s.child("UTF-8"));
        main.child(
            div()
                .flex_1()
                .min_h_0()
                .pt(px(13.))
                .pb(px(4.))
                .px(px(pad))
                .overflow_hidden()
                .capture_action(cx.listener(Self::continue_markdown_list))
                .child(editor),
        )
        .child(footer)
    }

    fn push_dialog(&self, plan: &PushPlan, window: &Window, p: Colors, cx: &Context<Self>) -> Div {
        let count = plan.files.len();
        let selected = plan.selected_count();
        let mut body = dialog("Git 推送", 560., window, p, cx);
        if count > 0 {
            let choices = row()
                .gap(px(6.))
                .text_color(p.muted)
                .child(format!("已选 {selected} / {count} 个文件"))
                .child(space())
                .children([("全选", true), ("清空", false)].map(|(label, checked)| {
                    clickable(label, Op::CheckFile(None, checked), cx)
                        .h(px(26.))
                        .px(px(8.))
                        .text_color(p.accent)
                        .hover(move |s| s.bg(p.hover))
                        .child(label)
                }));
            const HEIGHT: f32 = 38.;
            let list = uniform_list(
                "push-files",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let Some(plan) = &this.push_plan else {
                        return Vec::new();
                    };
                    range
                        .map(|i| {
                            let file = &plan.files[i];
                            let path = file.path.to_string_lossy().into_owned();
                            Checkbox::new(("push-file", i))
                                .checked(file.selected)
                                .accessibility_label(path.clone())
                                .tooltip(path.clone())
                                .on_click(cx.listener(move |this, checked, window, cx| {
                                    this.act(Op::CheckFile(Some(i), *checked), window, cx)
                                }))
                                .h(px(HEIGHT))
                                .w_full()
                                .px(px(10.))
                                .rounded(px(6.))
                                .items_center()
                                .hover(move |s| s.bg(p.hover))
                                .when(file.selected, |s| s.bg(p.selected))
                                .child(
                                    row()
                                        .gap(px(8.))
                                        .text_size(px(13.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .truncate()
                                                .text_color(p.text)
                                                .child(path),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(12.))
                                                .text_color(p.muted)
                                                .child(file.status),
                                        ),
                                )
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.push_scroll)
            .size_full();
            body = body.child(choices).child(
                div()
                    .relative()
                    .h(px(HEIGHT * count.min(10) as f32))
                    .max_h(window.viewport_size().height - px(245.))
                    .child(list)
                    .vertical_scrollbar(&self.push_scroll),
            );
        }
        if plan.ahead > 0 {
            body = body.child(
                div()
                    .text_color(p.muted)
                    .child(format!("将一并推送已有的 {} 个本地提交", plan.ahead)),
            );
        }
        let label = if selected == 0 && plan.ahead > 0 {
            "推送已有提交"
        } else {
            "提交并推送"
        };
        let confirm = button(label, I::GitBranch, Op::Push, true, p, cx)
            .when(!plan.can_push(), |s| s.opacity(0.45).cursor_default());
        dialog_actions(body, confirm, p, cx)
    }

    fn file_dialog(
        &self,
        form: &FileDialog,
        window: &Window,
        p: Colors,
        cx: &Context<Self>,
    ) -> Div {
        let (title, entry) = match form {
            FileDialog::Rename { entry, .. } => ("重命名文件", entry),
            FileDialog::Delete(entry) => ("删除文件", entry),
        };
        let mut body = dialog(title, 430., window, p, cx).child(
            div()
                .text_size(px(12.))
                .text_color(p.muted)
                .overflow_hidden()
                .child(entry.label.clone()),
        );
        let confirm = match form {
            FileDialog::Rename { name, .. } => {
                body = body.child(
                    row()
                        .border_1()
                        .border_color(p.line)
                        .rounded(px(8.))
                        .h(px(41.))
                        .child(Input::new(name).appearance(false).text_size(px(14.))),
                );
                button("重命名", I::PencilLine, Op::ConfirmFile, true, p, cx)
            }
            FileDialog::Delete(_) => {
                body = body.child("确定删除此文件？此操作无法撤销。");
                clickable("删除", Op::ConfirmFile, cx)
                    .gap(px(7.))
                    .h(px(33.))
                    .px(px(12.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(gpui::white())
                    .bg(cx.theme().danger)
                    .hover(|s| s.bg(rgb(0xb42318)))
                    .active(|s| s.bg(rgb(0x912018)))
                    .child(icon(I::Trash, 15.))
                    .child("删除")
            }
        };
        dialog_actions(body, confirm, p, cx)
    }

    fn composer(
        &self,
        form: &Composer,
        blog: &Blog,
        window: &Window,
        p: Colors,
        cx: &Context<Self>,
    ) -> Div {
        let field = |state: &Entity<InputState>| {
            row()
                .border_1()
                .border_color(p.line)
                .rounded(px(8.))
                .h(px(41.))
                .child(Input::new(state).appearance(false).text_size(px(14.)))
        };
        let option = |draft: bool, label: &'static str| {
            clickable(label, Op::Draft(draft), cx)
                .h(px(31.))
                .px(px(14.))
                .text_color(p.muted)
                .when(form.draft == draft, |s| {
                    s.text_color(p.accent).bg(p.selected)
                })
                .child(label)
        };
        let mut body = dialog("新建文章", 430., window, p, cx)
            .child(
                row()
                    .gap(px(4.))
                    .child(option(false, "文章"))
                    .child(option(true, "草稿")),
            )
            .child(field(&form.title))
            .child(field(&form.slug));
        if !blog.templates.is_empty() {
            body = body
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child("文章模板"),
                )
                .child(
                    row()
                        .id("templates")
                        .max_h(px(80.))
                        .overflow_y_scroll()
                        .flex_wrap()
                        .gap(px(5.))
                        .children(blog.templates.iter().enumerate().map(|(i, t)| {
                            clickable(("template", i), Op::Template(i), cx)
                                .h(px(30.))
                                .max_w_full()
                                .px(px(9.))
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .when(form.template == Some(i), |s| {
                                    s.bg(p.selected).text_color(p.accent)
                                })
                                .when(form.template != Some(i), |s| {
                                    s.bg(p.side).hover(move |s| s.bg(p.hover))
                                })
                                .child(div().truncate().child(t.clone()))
                        })),
                );
        }
        dialog_actions(
            body,
            button("创建", I::Plus, Op::Create, true, p, cx),
            p,
            cx,
        )
    }

    fn preview_page(&self, window: &Window, p: Colors, cx: &Context<Self>) -> Div {
        use gpui_kit::component::{
            Placement,
            button::{Button, ButtonCustomVariant, ButtonVariants},
        };

        let title = self
            .doc
            .as_ref()
            .map(|d| d.entry.title.clone())
            .unwrap_or_default();
        let mut bar = titlebar()
            .pl(inset(window))
            .pr(px(13.))
            .gap(px(10.))
            .border_b_1()
            .border_color(p.line)
            .child(button("编辑", I::ArrowLeft, Op::Back, false, p, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        if let Some(blog) = &self.blog
            && window.viewport_size().width > px(620.)
        {
            bar = bar.child(icon(I::Palette, 15.).text_color(p.muted)).child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(blog.theme.clone()),
            );
        }
        bar = bar.children(
            [("刷新预览", I::RefreshCw, Op::Preview)].map(|(tip, glyph, op)| {
                Button::new(tip)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .foreground(p.muted)
                            .hover_foreground(p.text)
                            .hover(p.hover)
                            .active(p.selected),
                    )
                    .size(px(32.))
                    .p_0()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .child(icon(glyph, 16.))
                    .accessibility_label(tip)
                    .tooltip(tip)
                    .tooltip_placement(Placement::Left)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(op.clone(), window, cx)),
                    )
            }),
        );
        let body = col().size_full().child(bar);
        if let Some(view) = &self.browser {
            view.resize(web_bounds(window));
            return body;
        }
        body.child(
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(16.))
                .p(px(24.))
                .child("无法加载应用内预览")
                .child(
                    div()
                        .max_w(px(560.))
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(self.preview_error.clone().unwrap_or_default()),
                )
                .child(button("重试预览", I::RefreshCw, Op::Preview, true, p, cx)),
        )
    }

    fn layout(&self, window: &Window, p: Colors, cx: &Context<Self>) -> Div {
        let width = f32::from(window.viewport_size().width);
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .text_size(px(13.))
            .text_color(p.text)
            .bg(p.paper)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenFolder, w, cx| this.act(Op::Open, w, cx)))
            .on_action(cx.listener(|this, _: &NewArticle, w, cx| this.act(Op::New, w, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, w, cx| this.act(Op::Sidebar, w, cx)))
            .on_action(cx.listener(|this, _: &Close, w, cx| this.act(Op::Quit, w, cx)))
            .on_action(cx.listener(|this, _: &Quit, w, cx| this.act(Op::Quit, w, cx)))
            .on_action(cx.listener(|this, _: &ShowAbout, w, cx| this.act(Op::About, w, cx)))
            .on_action(cx.listener(|this, _: &ShowSettings, w, cx| this.act(Op::Settings, w, cx)))
            .on_action(cx.listener(|this, _: &Save, w, cx| this.act(Op::Save, w, cx)))
            .on_action(cx.listener(|this, _: &Escape, w, cx| this.act(Op::Cancel, w, cx)))
            .on_action(cx.listener(|this, _: &TogglePreview, w, cx| {
                this.act(
                    if this.preview.is_some() {
                        Op::Back
                    } else {
                        Op::Preview
                    },
                    w,
                    cx,
                )
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, w, cx| {
                if let Some(path) = paths.paths().first() {
                    this.open(path.clone(), w, cx)
                }
            }));
        let Some(blog) = self.blog.as_ref().filter(|_| !self.switching_blog) else {
            return root.child(self.welcome(window, p, cx));
        };
        if self.preview.is_some() {
            return root.child(self.preview_page(window, p, cx));
        }
        let overlay = sidebar_overlay(window);
        let nav_width = (width * 0.18).round().clamp(164., 226.);
        let sidebar_width = if overlay {
            width.min(nav_width + 268.)
        } else {
            nav_width + (width * 0.23).round().clamp(206., 300.)
        };
        let sidebar = || {
            row()
                .w(px(sidebar_width))
                .h_full()
                .flex_shrink_0()
                .child(self.navigation(
                    blog,
                    nav_width,
                    window.viewport_size().height < px(640.),
                    p,
                    cx,
                ))
                .child(self.file_list(blog, overlay, p, cx))
        };
        let mut body = row().size_full();
        if self.sidebar && !overlay {
            body = body.child(sidebar());
        }
        let pane_width = if self.sidebar && !overlay {
            width - sidebar_width
        } else {
            width
        };
        root = root.child(body.child(self.workspace(blog, window, pane_width, p, cx)));
        if self.sidebar && overlay {
            root = root.child(
                row()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x15233849))
                    .child(sidebar().occlude())
                    .child(clickable("hide", Op::Sidebar, cx).flex_1().h_full()),
            );
        }
        if let Some(menu) = self.menu {
            root = root.child(self.menu(menu, p, cx));
        }
        if let Some(form) = &self.composer {
            root = root.child(self.composer(form, blog, window, p, cx));
        }
        if let Some(form) = &self.file_dialog {
            root = root.child(self.file_dialog(form, window, p, cx));
        }
        if let Some(plan) = &self.push_plan {
            root = root.child(self.push_dialog(plan, window, p, cx));
        }
        root
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const DURATION: Duration = Duration::from_millis(420);
        let p = Colors::new(cx);
        let root = self.layout(window, p, cx);
        let Some(transition) = &self.theme_transition else {
            return root;
        };
        let viewport = window
            .viewport_size()
            .to_device_pixels(window.scale_factor());
        let progress = transition.started.elapsed().div_duration_f32(DURATION);
        if progress >= 1. || cx.reduce_motion() || transition.previous.size(0) != viewport {
            self.theme_transition = None;
            return root;
        }
        window.request_animation_frame();
        root.child(transition.overlay(p.dark, progress))
    }
}
