use std::sync::mpsc;

use anyhow::Result;

use crate::{notify::UiNotifier, platform::TrayRect};

/// Commands emitted by the native system tray / menu-bar icon into the GPUI app loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayCommand {
    /// Primary click on the tray icon with its screen bounding rect (Windows & macOS).
    #[allow(dead_code)]
    ToggleAt(TrayRect),
    /// Toggle window visibility without a tray anchor rect (tray menu item or Linux SNI activate).
    Toggle,
    /// Quit Forma gracefully.
    Quit,
}

pub struct TrayController {
    inner: imp::PlatformTray,
}

impl TrayController {
    /// Initialize the platform system tray icon.
    ///
    /// Must be called **inside** `gpui::Application::new().run(...)` so macOS `GPUIApplication`
    /// has already been initialized as the shared `NSApplication` singleton.
    ///
    /// Returns `Ok(None)` on Linux desktops that do not expose a StatusNotifierWatcher host,
    /// allowing Forma to continue running as a normal desktop window.
    pub fn new(
        icon_rgba: Vec<u8>,
        icon_width: u32,
        icon_height: u32,
        toggle_label: &str,
        quit_label: &str,
        tx: mpsc::Sender<TrayCommand>,
        notifier: UiNotifier,
    ) -> Result<Option<Self>> {
        imp::PlatformTray::new(
            icon_rgba,
            icon_width,
            icon_height,
            toggle_label,
            quit_label,
            tx,
            notifier,
        )
        .map(|opt| opt.map(|inner| Self { inner }))
    }

    /// Update localized tray menu item labels when the user switches language.
    pub fn set_labels(&self, toggle_label: &str, quit_label: &str) {
        self.inner.set_labels(toggle_label, quit_label);
    }

    /// Query the tray icon's current screen bounding rect if supported by the OS.
    pub fn rect(&self) -> Option<TrayRect> {
        self.inner.rect()
    }

    /// Returns `true` while the tray icon is actively hosted by the desktop environment.
    pub fn is_active(&self) -> bool {
        self.inner.is_active()
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use std::sync::mpsc;

    use anyhow::{Context as _, Result};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    use super::TrayCommand;
    use crate::{notify::UiNotifier, platform::TrayRect};

    const MENU_ID_TOGGLE: &str = "toggle";
    const MENU_ID_QUIT: &str = "quit";

    pub struct PlatformTray {
        tray_icon: TrayIcon,
        toggle_item: MenuItem,
        quit_item: MenuItem,
    }

    impl PlatformTray {
        pub fn new(
            icon_rgba: Vec<u8>,
            icon_width: u32,
            icon_height: u32,
            toggle_label: &str,
            quit_label: &str,
            tx: mpsc::Sender<TrayCommand>,
            notifier: UiNotifier,
        ) -> Result<Option<Self>> {
            let tray_icon_image = Icon::from_rgba(icon_rgba, icon_width, icon_height)
                .context("failed to create the tray icon")?;

            let toggle_item = MenuItem::with_id(MENU_ID_TOGGLE, toggle_label, true, None);
            let quit_item = MenuItem::with_id(MENU_ID_QUIT, quit_label, true, None);
            let menu = Menu::new();
            menu.append(&toggle_item)
                .context("failed to add Show/Hide item to the tray menu")?;
            menu.append(&PredefinedMenuItem::separator())
                .context("failed to add separator to the tray menu")?;
            menu.append(&quit_item)
                .context("failed to add Quit item to the tray menu")?;

            let tray_icon = TrayIconBuilder::new()
                .with_tooltip("Forma")
                .with_icon(tray_icon_image)
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .build()
                .context("failed to create the system tray icon")?;

            let tray_tx = tx.clone();
            let tray_notifier = notifier.clone();
            TrayIconEvent::set_event_handler(Some(move |event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    rect,
                    ..
                } = event
                    && tray_tx
                        .send(TrayCommand::ToggleAt(TrayRect::from(rect)))
                        .is_ok()
                {
                    tray_notifier.notify();
                }
            }));

            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                let command = match event.id.0.as_str() {
                    MENU_ID_TOGGLE => Some(TrayCommand::Toggle),
                    MENU_ID_QUIT => Some(TrayCommand::Quit),
                    _ => None,
                };
                if let Some(command) = command
                    && tx.send(command).is_ok()
                {
                    notifier.notify();
                }
            }));

            Ok(Some(Self {
                tray_icon,
                toggle_item,
                quit_item,
            }))
        }

        pub fn set_labels(&self, toggle_label: &str, quit_label: &str) {
            self.toggle_item.set_text(toggle_label);
            self.quit_item.set_text(quit_label);
        }

        pub fn rect(&self) -> Option<TrayRect> {
            self.tray_icon.rect().map(TrayRect::from)
        }

        pub fn is_active(&self) -> bool {
            true
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::sync::mpsc;

    use anyhow::Result;
    use ksni::{
        Icon, MenuItem, ToolTip, Tray,
        blocking::{Handle, TrayMethods as _},
        menu::StandardItem,
    };

    use super::TrayCommand;
    use crate::{notify::UiNotifier, platform::TrayRect};

    struct FormaLinuxTray {
        icon: Icon,
        toggle_label: String,
        quit_label: String,
        tx: mpsc::Sender<TrayCommand>,
        notifier: UiNotifier,
    }

    impl FormaLinuxTray {
        fn emit(&self, command: TrayCommand) {
            if self.tx.send(command).is_ok() {
                self.notifier.notify();
            }
        }
    }

    impl Tray for FormaLinuxTray {
        fn id(&self) -> String {
            "forma".to_owned()
        }

        fn title(&self) -> String {
            "Forma".to_owned()
        }

        fn icon_pixmap(&self) -> Vec<Icon> {
            vec![self.icon.clone()]
        }

        fn tool_tip(&self) -> ToolTip {
            ToolTip {
                title: "Forma".to_owned(),
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            self.emit(TrayCommand::Toggle);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            vec![
                StandardItem {
                    label: self.toggle_label.clone(),
                    activate: Box::new(|tray: &mut Self| {
                        tray.emit(TrayCommand::Toggle);
                    }),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: self.quit_label.clone(),
                    activate: Box::new(|tray: &mut Self| {
                        tray.emit(TrayCommand::Quit);
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    pub struct PlatformTray {
        handle: Handle<FormaLinuxTray>,
    }

    impl PlatformTray {
        pub fn new(
            mut icon_rgba: Vec<u8>,
            icon_width: u32,
            icon_height: u32,
            toggle_label: &str,
            quit_label: &str,
            tx: mpsc::Sender<TrayCommand>,
            notifier: UiNotifier,
        ) -> Result<Option<Self>> {
            // StatusNotifierItem expects ARGB32 in network byte order.
            for pixel in icon_rgba.chunks_exact_mut(4) {
                pixel.rotate_right(1);
            }
            let tray = FormaLinuxTray {
                icon: Icon {
                    width: icon_width as i32,
                    height: icon_height as i32,
                    data: icon_rgba,
                },
                toggle_label: toggle_label.to_owned(),
                quit_label: quit_label.to_owned(),
                tx,
                notifier,
            };
            match tray.spawn() {
                Ok(handle) => Ok(Some(Self { handle })),
                Err(error) => {
                    eprintln!(
                        "Linux system tray unavailable ({error}); continuing in standalone window mode"
                    );
                    Ok(None)
                }
            }
        }

        pub fn set_labels(&self, toggle_label: &str, quit_label: &str) {
            let toggle = toggle_label.to_owned();
            let quit = quit_label.to_owned();
            let _ = self.handle.update(move |tray| {
                tray.toggle_label = toggle;
                tray.quit_label = quit;
            });
        }

        pub fn rect(&self) -> Option<TrayRect> {
            None
        }

        pub fn is_active(&self) -> bool {
            !self.handle.is_closed()
        }
    }

    impl Drop for PlatformTray {
        fn drop(&mut self) {
            let _ = self.handle.shutdown();
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod imp {
    use std::sync::mpsc;

    use anyhow::Result;

    use super::TrayCommand;
    use crate::{notify::UiNotifier, platform::TrayRect};

    pub struct PlatformTray;

    impl PlatformTray {
        pub fn new(
            _icon_rgba: Vec<u8>,
            _icon_width: u32,
            _icon_height: u32,
            _toggle_label: &str,
            _quit_label: &str,
            _tx: mpsc::Sender<TrayCommand>,
            _notifier: UiNotifier,
        ) -> Result<Option<Self>> {
            Ok(None)
        }

        pub fn set_labels(&self, _toggle_label: &str, _quit_label: &str) {}

        pub fn rect(&self) -> Option<TrayRect> {
            None
        }

        pub fn is_active(&self) -> bool {
            false
        }
    }
}
