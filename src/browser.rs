use anyhow::{Context as _, Result};
use gpui::{Application, Window};
use std::{cell::RefCell, rc::Rc};

pub struct Browser {
    view: wry::WebView,
    origin: Rc<RefCell<url::Origin>>,
    // Keep the context alive until after its view has been destroyed.
    #[cfg(windows)]
    _context: wry::WebContext,
}

pub fn application() -> Application {
    // GPUI's native Wayland windows cannot host WebKitGTK child windows.
    // XWayland supplies the same embedded child-window support on Wayland desktops.
    #[cfg(target_os = "linux")]
    return gpui_platform::linux(gpui::WindowingModes::X11);
    #[cfg(not(target_os = "linux"))]
    gpui_kit::application()
}

impl Browser {
    pub fn new(
        window: &Window,
        url: &str,
        bounds: wry::Rect,
        on_message: impl Fn(&str) + 'static,
    ) -> Result<Self> {
        #[cfg(target_os = "linux")]
        if !gtk::is_initialized_main_thread() {
            // GTK and GPUI must use the same X server, including under XWayland.
            gtk::gdk::set_allowed_backends("x11");
            gtk::init().context("无法初始化内嵌预览，请检查 GTK 和 X11/XWayland 环境")?;
        }

        #[cfg(windows)]
        let mut context = {
            let base = std::env::var_os("LOCALAPPDATA")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("Giorgio Hexo")
                .join("WebView2");
            std::fs::create_dir_all(&base).context("无法创建内嵌预览数据目录")?;
            wry::WebContext::new(Some(base))
        };
        #[cfg(windows)]
        let builder = wry::WebViewBuilder::new_with_web_context(&mut context);
        #[cfg(not(windows))]
        let builder = wry::WebViewBuilder::new();

        let origin = Rc::new(RefCell::new(url::Url::parse(url)?.origin()));
        let navigation_origin = origin.clone();
        let message_origin = origin.clone();
        let on_message = Rc::new(on_message);
        let navigation_message = on_message.clone();
        let navigate = Rc::new(move |target: String| {
            let Ok(target) = url::Url::parse(&target) else {
                return false;
            };
            if target.origin() == *navigation_origin.borrow() {
                return true;
            }
            if matches!(target.scheme(), "http" | "https") {
                navigation_message(target.as_str());
            }
            false
        });
        let new_window_navigation = navigate.clone();
        let builder = builder
            .with_incognito(true)
            .with_url(url)
            .with_bounds(bounds)
            .with_initialization_script(include_str!("browser.js"))
            .with_ipc_handler(move |request| {
                if url::Url::parse(&request.uri().to_string())
                    .is_ok_and(|url| url.origin() == *message_origin.borrow())
                {
                    on_message(request.body());
                }
            })
            .with_new_window_req_handler(move |target, _| {
                new_window_navigation(target);
                wry::NewWindowResponse::Deny
            })
            .with_navigation_handler(move |target| navigate(target));

        #[cfg(target_os = "linux")]
        let parent = X11Parent(window);
        #[cfg(target_os = "linux")]
        let view = builder.build_as_child(&parent);
        #[cfg(not(target_os = "linux"))]
        let view = builder.build_as_child(window);

        #[cfg(windows)]
        let view =
            view.context("无法加载内嵌预览，请确认已安装 Microsoft Edge WebView2 Runtime")?;
        #[cfg(not(windows))]
        let view = view.context("无法加载内嵌预览")?;

        Ok(Self {
            view,
            origin,
            #[cfg(windows)]
            _context: context,
        })
    }

    pub fn navigate(&self, url: &str) -> Result<()> {
        let previous = self.origin.replace(url::Url::parse(url)?.origin());
        if let Err(error) = self.view.load_url(url) {
            self.origin.replace(previous);
            return Err(error).context("无法刷新内嵌预览");
        }
        Ok(())
    }

    pub fn resize(&self, bounds: wry::Rect) {
        let _ = self.view.set_bounds(bounds);
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.view.focus_parent();
    }
}

#[cfg(target_os = "linux")]
pub fn pump_events() {
    if gtk::is_initialized_main_thread() {
        let started = std::time::Instant::now();
        for _ in 0..64 {
            if !gtk::events_pending() || started.elapsed() >= std::time::Duration::from_millis(4) {
                break;
            }
            gtk::main_iteration_do(false);
        }
    }
}

// GPUI exposes XCB handles; Wry accepts the equivalent Xlib window ID.
#[cfg(target_os = "linux")]
struct X11Parent<'a>(&'a Window);

#[cfg(target_os = "linux")]
impl wry::raw_window_handle::HasWindowHandle for X11Parent<'_> {
    fn window_handle(
        &self,
    ) -> std::result::Result<
        wry::raw_window_handle::WindowHandle<'_>,
        wry::raw_window_handle::HandleError,
    > {
        use wry::raw_window_handle::{
            HandleError, RawWindowHandle, WindowHandle, XlibWindowHandle,
        };

        let handle = wry::raw_window_handle::HasWindowHandle::window_handle(self.0)?;
        match handle.as_raw() {
            RawWindowHandle::Xcb(xcb) => {
                let mut xlib = XlibWindowHandle::new(xcb.window.get().into());
                xlib.visual_id = xcb.visual_id.map_or(0, |id| id.get().into());
                // Both APIs identify the same live X11 window by its XID.
                // The returned handle borrows the GPUI window through self.
                Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Xlib(xlib)) })
            }
            RawWindowHandle::Xlib(_) => Ok(handle),
            _ => Err(HandleError::NotSupported),
        }
    }
}
