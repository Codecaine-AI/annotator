//! The screen as the modes see it: the window server's window list, the app in front, and
//! ScreenCaptureKit screenshots. Annotate records with these (`crate::capture`); Capture takes
//! one PNG of the front window (`window_png`).

use screencapturekit::prelude::*;
use screencapturekit::screenshot_manager::{CGImageExt, SCScreenshotManager};

/// One window as the window server reported it, in global points.
#[derive(Clone, Debug, PartialEq)]
pub struct RawWindow {
    pub id: u32,
    pub pid: i32,
    pub owner: String,
    pub title: String,
    pub bounds: [f64; 4],
    pub layer: i32,
    pub alpha: f64,
}

/// What the log needs to know about a window's app.
#[derive(Clone, Debug, PartialEq)]
pub struct AppMeta {
    pub bundle_id: Option<String>,
    /// A Dock app (`NSApplicationActivationPolicyRegular`), not an agent or overlay.
    pub regular: bool,
}

/// Reads the on-screen window list (front to back) from the window server.
pub fn raw_windows() -> Vec<RawWindow> {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_graphics::window::{
        copy_window_info, kCGNullWindowID, kCGWindowListExcludeDesktopElements,
        kCGWindowListOptionOnScreenOnly,
    };

    let Some(list) = copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    ) else {
        return Vec::new();
    };
    let key = CFString::from_static_string;
    let (k_number, k_pid, k_owner, k_name, k_layer, k_alpha, k_bounds) = (
        key("kCGWindowNumber"),
        key("kCGWindowOwnerPID"),
        key("kCGWindowOwnerName"),
        key("kCGWindowName"),
        key("kCGWindowLayer"),
        key("kCGWindowAlpha"),
        key("kCGWindowBounds"),
    );
    let (k_x, k_y, k_w, k_h) = (key("X"), key("Y"), key("Width"), key("Height"));
    let number = |dict: &CFDictionary<CFString, CFType>, k: &CFString| -> Option<f64> {
        dict.find(k)?.downcast::<CFNumber>()?.to_f64()
    };
    let string = |dict: &CFDictionary<CFString, CFType>, k: &CFString| -> String {
        dict.find(k)
            .and_then(|v| v.downcast::<CFString>())
            .map(|s| s.to_string())
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    for item in list.iter() {
        let ptr = *item as CFDictionaryRef;
        if ptr.is_null() {
            continue;
        }
        let dict: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(ptr) };
        let Some(bounds) = dict
            .find(&k_bounds)
            .and_then(|v| v.downcast::<CFDictionary>())
        else {
            continue;
        };
        let bounds: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(bounds.as_concrete_TypeRef()) };
        out.push(RawWindow {
            id: number(&dict, &k_number).unwrap_or(0.0) as u32,
            pid: number(&dict, &k_pid).unwrap_or(0.0) as i32,
            owner: string(&dict, &k_owner),
            title: string(&dict, &k_name),
            bounds: [
                number(&bounds, &k_x).unwrap_or(0.0),
                number(&bounds, &k_y).unwrap_or(0.0),
                number(&bounds, &k_w).unwrap_or(0.0),
                number(&bounds, &k_h).unwrap_or(0.0),
            ],
            layer: number(&dict, &k_layer).unwrap_or(0.0) as i32,
            alpha: number(&dict, &k_alpha).unwrap_or(1.0),
        });
    }
    out
}

pub fn app_meta_of(pid: i32) -> AppMeta {
    use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
    match NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        Some(app) => AppMeta {
            bundle_id: app.bundleIdentifier().map(|b| b.to_string()),
            regular: app.activationPolicy() == NSApplicationActivationPolicy::Regular,
        },
        None => AppMeta {
            bundle_id: None,
            regular: false,
        },
    }
}

/// The app in front, when it is not Parley itself: its pid, name and bundle id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontApp {
    pub pid: i32,
    pub name: String,
    pub bundle_id: Option<String>,
}

/// The frontmost app (`NSWorkspace`), or `None` when Parley is in front or nothing is.
pub fn front_app() -> Option<FrontApp> {
    use objc2_app_kit::NSWorkspace;
    objc2::rc::autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let pid = app.processIdentifier();
        if pid <= 0 || pid == std::process::id() as i32 {
            return None;
        }
        Some(FrontApp {
            pid,
            name: app
                .localizedName()
                .map(|name| name.to_string())
                .unwrap_or_default(),
            bundle_id: app.bundleIdentifier().map(|id| id.to_string()),
        })
    })
}

/// The longest edge of a window PNG, in pixels: a Retina window up to 2 560 points wide keeps
/// every pixel.
pub const WINDOW_PNG_EDGE: f64 = 5_120.0;

/// One screenshot through `filter` at `config`'s size, as RGBA rows.
pub fn sck_rgba(
    filter: &SCContentFilter,
    config: &SCStreamConfiguration,
) -> Option<(u32, u32, Vec<u8>)> {
    let image = SCScreenshotManager::capture_image(filter, config).ok()?;
    let width = u32::try_from(image.width()).ok()?;
    let height = u32::try_from(image.height()).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let rgba = image.rgba_data().ok()?;
    if rgba.len() != (width as usize) * (height as usize) * 4 {
        return None;
    }
    Some((width, height, rgba))
}

/// The pixel size of a window `points` big at `scale` pixels a point, its long edge at most
/// `WINDOW_PNG_EDGE`.
pub fn window_pixels(points: [f64; 2], scale: f64) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        2.0
    };
    let [w, h] = points.map(|v| (v * scale).max(1.0));
    let shrink = (WINDOW_PNG_EDGE / w.max(h)).min(1.0);
    (
        (w * shrink).round().max(1.0) as u32,
        (h * shrink).round().max(1.0) as u32,
    )
}

/// One PNG of the window `window_id` alone (no other window, no shadow, no pointer), by
/// ScreenCaptureKit. Needs Screen Recording; an error says why there is none.
pub fn window_png(window_id: u32) -> Result<Vec<u8>, String> {
    let content =
        SCShareableContent::get().map_err(|e| format!("Screen Recording is off ({e:?})"))?;
    let window = content
        .windows()
        .into_iter()
        .find(|w| w.window_id() == window_id)
        .ok_or("the window is gone")?;
    let filter = SCContentFilter::create()
        .with_window(&window)
        .build()
        .map_err(|e| format!("no content filter ({e:?})"))?;
    let rect = filter.content_rect();
    let (width, height) = window_pixels(
        [rect.size.width, rect.size.height],
        f64::from(filter.point_pixel_scale()),
    );
    let config = SCStreamConfiguration::new()
        .with_width(width)
        .with_height(height)
        .with_shows_cursor(false);
    let (w, h, rgba) = sck_rgba(&filter, &config).ok_or("ScreenCaptureKit gave no image")?;
    encode_png(w, h, &rgba).map_err(|e| format!("PNG: {e}"))
}

/// RGBA rows as a PNG.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::with_capacity((rgba.len() / 8).max(16_384));
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(rgba)?;
        writer.finish()?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_png_keeps_retina_pixels_and_caps_a_huge_window() {
        assert_eq!(window_pixels([800.0, 600.0], 2.0), (1600, 1200));
        assert_eq!(window_pixels([800.0, 600.0], 1.0), (800, 600));
        assert_eq!(window_pixels([6_000.0, 1_000.0], 2.0), (5_120, 853));
        assert_eq!(window_pixels([800.0, 600.0], 0.0), (1600, 1200));
    }
}
