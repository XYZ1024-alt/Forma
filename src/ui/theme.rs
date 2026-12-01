use gpui::{Hsla, WindowAppearance, rgb, rgba};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub const fn next(self) -> Self {
        match self {
            Self::System => Self::Dark,
            Self::Dark => Self::Light,
            Self::Light => Self::System,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub is_dark: bool,
    pub window_bg: Hsla,
    pub titlebar_bg: Hsla,
    pub surface: Hsla,
    pub surface_elevated: Hsla,
    pub surface_subtle: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_disabled: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_soft: Hsla,
    pub accent_fg: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub badge_image: Hsla,
    pub badge_image_soft: Hsla,
    pub badge_video: Hsla,
    pub badge_video_soft: Hsla,
    pub badge_audio: Hsla,
    pub badge_audio_soft: Hsla,
    pub overlay_scrim: Hsla,
}

impl Theme {
    pub fn resolve(mode: ThemeMode, appearance: WindowAppearance) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
            ThemeMode::System => match appearance {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
                WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
            },
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            // Deep charcoal tuned for Win32 Blurred/Acrylic backdrop (~91% alpha).
            window_bg: Hsla::from(rgba(0x111318e8)),
            titlebar_bg: Hsla::from(rgba(0x0d0f14f0)),
            surface: Hsla::from(rgba(0x181b22f2)),
            surface_elevated: Hsla::from(rgba(0x212530f7)),
            surface_subtle: Hsla::from(rgba(0x13161deb)),
            border: Hsla::from(rgba(0x2a2f3de0)),
            border_strong: Hsla::from(rgba(0x3e465af2)),
            text: Hsla::from(rgb(0xf1f3f9)),
            text_muted: Hsla::from(rgb(0x96a0b5)),
            text_disabled: Hsla::from(rgb(0x5e667a)),
            accent: Hsla::from(rgb(0x5c7cfa)),
            accent_hover: Hsla::from(rgb(0x708dff)),
            accent_soft: Hsla::from(rgba(0x5c7cfa29)),
            accent_fg: Hsla::from(rgb(0xffffff)),
            success: Hsla::from(rgb(0x34d399)),
            success_soft: Hsla::from(rgba(0x34d39924)),
            warning: Hsla::from(rgb(0xfbbf24)),
            warning_soft: Hsla::from(rgba(0xfbbf2424)),
            danger: Hsla::from(rgb(0xf87171)),
            danger_soft: Hsla::from(rgba(0xf8717124)),
            badge_image: Hsla::from(rgb(0x2dd4bf)),
            badge_image_soft: Hsla::from(rgba(0x2dd4bf24)),
            badge_video: Hsla::from(rgb(0x818cf8)),
            badge_video_soft: Hsla::from(rgba(0x818cf826)),
            badge_audio: Hsla::from(rgb(0xfb923c)),
            badge_audio_soft: Hsla::from(rgba(0xfb923c24)),
            overlay_scrim: Hsla::from(rgba(0x090b10b8)),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            // Refined frost tuned for Win32 Blurred/Acrylic backdrop (~93% alpha).
            window_bg: Hsla::from(rgba(0xf5f7fbed)),
            titlebar_bg: Hsla::from(rgba(0xedf0f7f2)),
            surface: Hsla::from(rgba(0xfffffff5)),
            surface_elevated: Hsla::from(rgba(0xeef1f7fa)),
            surface_subtle: Hsla::from(rgba(0xe8ecf4eb)),
            border: Hsla::from(rgba(0xd6dce8f2)),
            border_strong: Hsla::from(rgb(0xb4bfd4)),
            text: Hsla::from(rgb(0x111622)),
            text_muted: Hsla::from(rgb(0x525e75)),
            text_disabled: Hsla::from(rgb(0x8c97ad)),
            accent: Hsla::from(rgb(0x3b5bdb)),
            accent_hover: Hsla::from(rgb(0x2f4cc9)),
            accent_soft: Hsla::from(rgba(0x3b5bdb1f)),
            accent_fg: Hsla::from(rgb(0xffffff)),
            success: Hsla::from(rgb(0x0d8259)),
            success_soft: Hsla::from(rgba(0x0d82591c)),
            warning: Hsla::from(rgb(0xb4690e)),
            warning_soft: Hsla::from(rgba(0xd977061f)),
            danger: Hsla::from(rgb(0xdc2626)),
            danger_soft: Hsla::from(rgba(0xdc26261a)),
            badge_image: Hsla::from(rgb(0x0f766e)),
            badge_image_soft: Hsla::from(rgba(0x0f766e1c)),
            badge_video: Hsla::from(rgb(0x4f46e5)),
            badge_video_soft: Hsla::from(rgba(0x4f46e51c)),
            badge_audio: Hsla::from(rgb(0xc2410c)),
            badge_audio_soft: Hsla::from(rgba(0xc2410c1c)),
            overlay_scrim: Hsla::from(rgba(0x0f172a61)),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::WindowAppearance;

    use super::{Theme, ThemeMode};

    #[test]
    fn theme_mode_cycles_system_dark_light() {
        assert_eq!(ThemeMode::default(), ThemeMode::System);
        assert_eq!(ThemeMode::System.next(), ThemeMode::Dark);
        assert_eq!(ThemeMode::Dark.next(), ThemeMode::Light);
        assert_eq!(ThemeMode::Light.next(), ThemeMode::System);
    }

    #[test]
    fn resolve_respects_explicit_and_system_appearance() {
        assert!(Theme::resolve(ThemeMode::System, WindowAppearance::Dark).is_dark);
        assert!(Theme::resolve(ThemeMode::System, WindowAppearance::VibrantDark).is_dark);
        assert!(!Theme::resolve(ThemeMode::System, WindowAppearance::Light).is_dark);
        assert!(!Theme::resolve(ThemeMode::System, WindowAppearance::VibrantLight).is_dark);

        assert!(Theme::resolve(ThemeMode::Dark, WindowAppearance::Light).is_dark);
        assert!(!Theme::resolve(ThemeMode::Light, WindowAppearance::Dark).is_dark);
    }
}
