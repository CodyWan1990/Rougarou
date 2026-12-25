use std::{collections::HashMap, io};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::element::{memory::MemoryRenderBuffer, solid::SolidColorBuffer},
    },
    input::pointer::CursorIcon,
    utils::{Logical, Point, Transform},
};
use xcursor::{CursorTheme, parser::parse_xcursor};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorSettings {
    theme: String,
    size: u32,
}

impl CursorSettings {
    pub fn theme_name(&self) -> &str {
        &self.theme
    }

    pub fn pixel_size(&self) -> u32 {
        self.size
    }

    pub fn environment() -> Self {
        Self {
            theme: std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into()),
            size: std::env::var("XCURSOR_SIZE")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(24),
        }
    }

    pub fn configured(&self, theme: Option<&str>, size: Option<u16>) -> Self {
        Self {
            theme: theme.unwrap_or(&self.theme).into(),
            size: size.map_or(self.size, u32::from),
        }
    }

    pub fn matches(&self, defaults: &Self, theme: Option<&str>, size: Option<u16>) -> bool {
        self.theme == theme.unwrap_or(&defaults.theme)
            && self.size == size.map_or(defaults.size, u32::from)
    }

    pub fn environment_values(&self) -> [(&'static str, String); 2] {
        [
            ("XCURSOR_THEME", self.theme.clone()),
            ("XCURSOR_SIZE", self.size.to_string()),
        ]
    }
}

#[derive(Clone)]
pub struct Cursor {
    pub buffer: MemoryRenderBuffer,
    pub hotspot: Point<i32, Logical>,
}

pub struct CursorCache {
    settings: CursorSettings,
    theme: CursorTheme,
    cache: HashMap<CursorIcon, Option<Cursor>>,
    pub current: Option<Cursor>,
    pub fallback: SolidColorBuffer,
}

impl CursorCache {
    pub fn new(settings: CursorSettings) -> Self {
        let theme = CursorTheme::load(settings.theme_name());
        let current = Cursor::load_with_theme(&theme, settings.pixel_size(), CursorIcon::Default)
            .map_err(|error| {
                tracing::warn!(?error, "could not load cursor theme; using fallback cursor")
            })
            .ok();
        let cache = HashMap::from([(CursorIcon::Default, current.clone())]);
        Self {
            settings,
            theme,
            cache,
            current,
            fallback: SolidColorBuffer::new((12, 12), [1.0, 1.0, 1.0, 1.0]),
        }
    }

    pub fn select(&mut self, settings: &CursorSettings, icon: CursorIcon) -> Result<(), String> {
        if self.settings != *settings {
            self.cache.clear();
            self.theme = CursorTheme::load(settings.theme_name());
            self.settings = settings.clone();
        }
        if let Some(cached) = self.cache.get(&icon) {
            if let Some(cursor) = cached {
                self.current = Some(cursor.clone());
            }
            return Ok(());
        }
        match Cursor::load_with_theme(&self.theme, settings.pixel_size(), icon) {
            Ok(cursor) => {
                self.cache.insert(icon, Some(cursor.clone()));
                self.current = Some(cursor);
                Ok(())
            }
            Err(error) => {
                self.cache.insert(icon, None);
                Err(format!("could not load cursor theme: {error}"))
            }
        }
    }

    pub fn select_matching(
        &mut self,
        defaults: &CursorSettings,
        theme: Option<&str>,
        size: Option<u16>,
        icon: CursorIcon,
    ) -> Result<(), String> {
        if self.settings.matches(defaults, theme, size)
            && let Some(cached) = self.cache.get(&icon)
        {
            if let Some(cursor) = cached {
                self.current = Some(cursor.clone());
            }
            return Ok(());
        }
        let settings = defaults.configured(theme, size);
        self.select(&settings, icon)
    }
}

impl Cursor {
    pub fn load_with_theme(theme: &CursorTheme, size: u32, icon: CursorIcon) -> io::Result<Self> {
        let path = fallback_icons(icon)
            .find_map(|icon| load_icon(theme, icon))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "theme has no default cursor")
            })?;
        let data = std::fs::read(path)?;
        let images = parse_xcursor(&data)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid XCursor file"))?;
        let image = nearest_image(images, size)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "empty XCursor file"))?;
        let buffer = MemoryRenderBuffer::from_slice(
            &image.pixels_rgba,
            Fourcc::Argb8888,
            (image.width as i32, image.height as i32),
            1,
            Transform::Normal,
            None,
        );
        Ok(Self {
            buffer,
            hotspot: (image.xhot as i32, image.yhot as i32).into(),
        })
    }
}

fn fallback_icons(icon: CursorIcon) -> impl Iterator<Item = CursorIcon> {
    std::iter::once(icon).chain((icon != CursorIcon::Default).then_some(CursorIcon::Default))
}

fn load_icon(theme: &CursorTheme, icon: CursorIcon) -> Option<std::path::PathBuf> {
    std::iter::once(icon.name())
        .chain(icon.alt_names().iter().copied())
        .find_map(|name| theme.load_icon(name))
}

fn nearest_image(
    images: Vec<xcursor::parser::Image>,
    requested_size: u32,
) -> Option<xcursor::parser::Image> {
    images
        .into_iter()
        .min_by_key(|image| requested_size.abs_diff(image.size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcursor::parser::Image;

    fn image(size: u32) -> Image {
        Image {
            size,
            width: size,
            height: size,
            xhot: 0,
            yhot: 0,
            delay: 0,
            pixels_rgba: vec![],
            pixels_argb: vec![],
        }
    }

    #[test]
    fn selects_nearest_cursor_size() {
        assert_eq!(
            nearest_image(vec![image(16), image(24), image(48)], 30)
                .unwrap()
                .size,
            24
        );
        assert!(nearest_image(Vec::new(), 24).is_none());
    }
}
