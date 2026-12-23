//! Window that shows GOG's own login page.

use anyhow::Context;
use muda::{Menu, PredefinedMenuItem, Submenu};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::macos::EventLoopBuilderExtMacOS;
use winit::window::{Window, WindowId};
use wry::{Rect, WebView, WebViewBuilder};
use yaumm_core::gog;
use yaumm_core::secrets::Secret;
use yaumm_core::tr;

pub const SUBCOMMAND: &str = "gog-login-window";

const SIZE: LogicalSize<f64> = LogicalSize::new(480.0, 720.0);

/// Shows the login page and prints the login code to standard output.
pub fn run() -> anyhow::Result<()> {
    let event_loop = EventLoop::<Secret>::with_user_event()
        .with_default_menu(false)
        .build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut window = LoginWindow {
        login_url: gog::login_url()?,
        proxy: event_loop.create_proxy(),
        menu: edit_menu()?,
        view: None,
        outcome: None,
    };
    event_loop.run_app(&mut window)?;
    let code = window.outcome.with_context(|| {
        tr!(
            "The window was closed without signing in",
            "Das Fenster wurde ohne Anmeldung geschlossen"
        )
    })??;
    println!("{}", code.expose());
    Ok(())
}

/// macOS only offers copy and paste shortcuts if the menu contains them.
fn edit_menu() -> anyhow::Result<Menu> {
    let application = Submenu::with_items("YaUMM", true, &[&PredefinedMenuItem::quit(None)])?;
    let edit = Submenu::with_items(
        tr!("Edit", "Bearbeiten"),
        true,
        &[
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::select_all(None),
        ],
    )?;
    Ok(Menu::with_items(&[&application, &edit])?)
}

/// Child views do not follow the size of their window by themselves.
fn full_area(size: PhysicalSize<u32>, scale_factor: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: size.to_logical::<f64>(scale_factor).into(),
    }
}

struct LoginWindow {
    login_url: String,
    proxy: EventLoopProxy<Secret>,
    menu: Menu,
    // The web view has to be dropped before its window.
    view: Option<(WebView, Window)>,
    outcome: Option<anyhow::Result<Secret>>,
}

impl LoginWindow {
    fn open(&self, event_loop: &ActiveEventLoop) -> anyhow::Result<(WebView, Window)> {
        let attributes = Window::default_attributes()
            .with_title(tr!("Sign in to GOG", "Bei GOG anmelden"))
            .with_inner_size(SIZE);
        let window = event_loop.create_window(attributes)?;
        let proxy = self.proxy.clone();
        let view = WebViewBuilder::new()
            .with_url(&self.login_url)
            // Neither cookies nor form data stay on disk.
            .with_incognito(true)
            .with_navigation_handler(move |address| {
                let Some(code) = gog::authorization_code(&address) else {
                    return true;
                };
                // Fails only if the window is already closing.
                let _ = proxy.send_event(code);
                false
            })
            .with_bounds(full_area(window.inner_size(), window.scale_factor()))
            // `build` would replace winit's content view, which makes winit
            // crash as soon as the window loses focus.
            .build_as_child(&window)?;
        window.focus_window();
        Ok((view, window))
    }
}

impl ApplicationHandler<Secret> for LoginWindow {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if cause == StartCause::Init {
            self.menu.init_for_nsapp();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() {
            return;
        }
        match self.open(event_loop) {
            Ok(view) => self.view = Some(view),
            Err(error) => {
                self.outcome = Some(Err(error));
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, code: Secret) {
        self.outcome = Some(Ok(code));
        event_loop.exit();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match (event, &self.view) {
            (WindowEvent::CloseRequested, _) => event_loop.exit(),
            (WindowEvent::Resized(size), Some((view, window))) => {
                // A failed resize only affects the layout until the next one.
                let _ = view.set_bounds(full_area(size, window.scale_factor()));
            }
            _ => {}
        }
    }
}
