//! Font loading and cell metrics.
//!
//! Platform font engines are used to rasterize individual glyphs and nothing else — never
//! for line layout. The grid is the layout.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// Fallback chain from the handoff (README, "Assets"). JetBrains Mono is the design
/// font; the others keep the app usable if it is missing.
#[cfg(target_os = "macos")]
pub const FALLBACK_CHAIN: [&str; 4] = ["JetBrains Mono", "JetBrainsMonoNL", "SF Mono", "Menlo"];

#[cfg(windows)]
pub const FALLBACK_CHAIN: [&str; 4] = ["JetBrains Mono", "Cascadia Mono", "Consolas", "Courier New"];

/// JetBrains Mono's authored terminal advance. It deliberately remains fractional;
/// measuring a fallback face here would let the grid drift when the installed fallback
/// differs from the bundled design face.
pub const CELL_WIDTH_RATIO: f64 = 0.60;

/// The chain a user-named family produces: their name first, then [`FALLBACK_CHAIN`].
#[must_use]
pub fn preferred_chain(preferred: Option<&str>) -> Vec<&str> {
    let mut chain: Vec<&str> = Vec::with_capacity(FALLBACK_CHAIN.len() + 1);
    if let Some(name) = preferred.map(str::trim).filter(|name| !name.is_empty()) {
        chain.push(name);
    }
    chain.extend_from_slice(&FALLBACK_CHAIN);
    chain
}

/// Narrows `families` to the ones containing `query`, with spacing and case folded out
/// ([`family_equals`]'s normalisation, a **substring** test rather than an equality one).
#[must_use]
pub fn filter_families<'a>(families: &'a [String], query: &str) -> Vec<&'a str> {
    let query = norm_family(query);
    if query.is_empty() {
        return families.iter().map(String::as_str).collect();
    }
    families
        .iter()
        .map(String::as_str)
        .filter(|family| norm_family(family).contains(&query))
        .collect()
}

/// The family `name` actually resolves to, read the same chain the grid does
/// ([`Font::preferred`]), but only when it differs from what was typed.
#[must_use]
pub fn resolved_family_if_different(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let font = Font::preferred(Some(trimmed), 12.0, 1.0).ok()?;
    let resolved = font.family().to_string();
    if family_matches(trimmed, &resolved) {
        None
    } else {
        Some(resolved)
    }
}

/// Snaps a point value to a whole device pixel.
pub fn snap(points: f64, scale: f64) -> f64 {
    (points * scale).round() / scale
}

pub(super) fn cell_height_for(face_height: f64, scale: f64, line_height: f64) -> f64 {
    let line_height = if line_height.is_finite() {
        line_height.max(1.0)
    } else {
        1.0
    };
    (face_height * line_height * scale).round().max(1.0) / scale
}

/// Spaces and case folded out.
pub(super) fn norm_family(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase()
}

/// Whether `actual` is the family `requested` asked for — a **prefix** test.
pub(super) fn family_matches(requested: &str, actual: &str) -> bool {
    norm_family(actual).starts_with(&norm_family(requested))
}

/// Whether two family names denote the same family, ignoring spacing and case.
#[must_use]
pub fn family_equals(a: &str, b: &str) -> bool {
    norm_family(a) == norm_family(b)
}

#[derive(Debug)]
pub enum FontError {
    NoneAvailable,
}

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoneAvailable => write!(
                f,
                "none of the fallback fonts could be loaded: {}",
                FALLBACK_CHAIN.join(", ")
            ),
        }
    }
}

impl std::error::Error for FontError {}
