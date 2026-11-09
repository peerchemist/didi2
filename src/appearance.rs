use crate::DesktopStyle;

pub fn detect(requested: Option<&str>) -> Result<DesktopStyle, String> {
    if let Some(requested) = requested.filter(|value| *value != "auto") {
        return match requested {
            "macos" => Ok(DesktopStyle::Macos),
            "adwaita" => Ok(DesktopStyle::Adwaita),
            "breeze" => Ok(DesktopStyle::Breeze),
            "classic" => Ok(DesktopStyle::Classic),
            _ => Err(format!(
                "Unknown style '{requested}'; choose auto, macos, adwaita, breeze or classic"
            )),
        };
    }
    let desktop = [
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
        "DESKTOP_SESSION",
    ]
    .iter()
    .find_map(|name| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    })
    .unwrap_or_default();
    let kde = std::env::var("KDE_FULL_SESSION").is_ok_and(|value| value == "true" || value == "1");
    Ok(platform_style(std::env::consts::OS, &desktop, kde))
}

fn platform_style(platform: &str, desktop: &str, kde: bool) -> DesktopStyle {
    if platform == "macos" {
        return DesktopStyle::Macos;
    }
    if platform == "linux" {
        let desktop = desktop.to_ascii_lowercase();
        if desktop.contains("kde") || desktop.contains("plasma") {
            return DesktopStyle::Breeze;
        }
        if desktop.contains("gnome") || desktop.split(':').any(|name| name == "ubuntu") {
            return DesktopStyle::Adwaita;
        }
        if kde {
            return DesktopStyle::Breeze;
        }
    }
    DesktopStyle::Classic
}

pub fn color_scheme(requested: &str) -> Result<Option<bool>, String> {
    match requested {
        "system" => Ok(None),
        "light" => Ok(Some(false)),
        "dark" => Ok(Some(true)),
        _ => Err(format!(
            "Unknown color scheme '{requested}'; choose system, light or dark"
        )),
    }
}

pub fn window_theme(dark: Option<bool>) -> Option<i_slint_backend_winit::winit::window::Theme> {
    use i_slint_backend_winit::winit::window::Theme;
    dark.map(|dark| if dark { Theme::Dark } else { Theme::Light })
}

pub fn sync_window(window: &slint::Window, dark: Option<bool>) {
    use i_slint_backend_winit::WinitWindowAccessor;
    window.with_winit_window(|window| window.set_theme(window_theme(dark)));
}
