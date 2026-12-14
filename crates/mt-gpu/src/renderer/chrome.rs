use super::*;

/// The terminal header's entry point to the application-wide Settings window.
///
/// Its ink intentionally uses the Settings window's `saved on change` tier: both are
/// `fg` at 34% alpha. Keeping the fraction here, next to the glyph that needs it,
/// prevents a future chrome retheme from quietly making the two affordances disagree.
pub(super) const SETTINGS_BUTTON_INK_ALPHA: f32 = 0.34;
const SETTINGS_BUTTON_HOVER_INK_ALPHA: f32 = 0.72;
/// Short enough to feel immediate, but long enough to soften a pointer crossing the edge.
const SETTINGS_BUTTON_HOVER_FADE_SECONDS: f64 = 0.250;
const SETTINGS_BUTTON_GLYPH: &str = "\u{2699}";
/// `⚙`'s visible outline occupies only about 60% of its typographic em square. At 24 pt
/// that outline, rather than the font's invisible side bearing, matches the 14 pt traffic
/// lights on the other side of the header.
const SETTINGS_BUTTON_SIZE_PT: f64 = 24.0;
const SETTINGS_BUTTON_HIT_PT: f64 = 28.0;
#[cfg(not(windows))]
const SETTINGS_BUTTON_RIGHT_INSET_PT: f64 = 12.0;
#[cfg(windows)]
const WIN_CAPTION_BUTTON_W_PT: f64 = 46.0;
#[cfg(windows)]
const WIN_CAPTION_TOTAL_W_PT: f64 = WIN_CAPTION_BUTTON_W_PT * 3.0;
// const SETTINGS_UPDATE_BADGE_DIAMETER_PT: f64 = 5.0;
const SETTINGS_UPDATE_BADGE_DIAMETER_PT: f64 = 6.0;
/// Device pixels: a precise 1–2 px visual gap, independent of backing scale.
const SETTINGS_UPDATE_BADGE_GAP_PX: f64 = 1.5;
/// Optical correction for the gear's uneven outer teeth: its ink bounds extend farther
/// right and higher than the visual mass, so the badge needs a small inward nudge.
// const SETTINGS_UPDATE_BADGE_OPTICAL_OFFSET_PX: [f64; 2] = [-8.0, 2.0];
const SETTINGS_UPDATE_BADGE_OPTICAL_OFFSET_PX: [f64; 2] = [-10.0, 2.0];

/// Geometry shared by the header's drawing and its hit test.
///
/// Coordinates are device pixels from the window's top-left, as are all chrome
/// primitives. The visible gear remains 12 pt from the right edge while the target is
/// enlarged to the platform's conventional 28 pt control size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SettingsButtonGeometry {
    icon: [f64; 4],
    hit: [f64; 4],
}

impl SettingsButtonGeometry {
    fn contains(self, point: [f64; 2]) -> bool {
        let [x, y, width, height] = self.hit;
        point[0] >= x && point[0] < x + width && point[1] >= y && point[1] < y + height
    }
}

fn settings_button_geometry(
    viewport_width: f64,
    header_height: f64,
    backing_scale: f64,
) -> Option<SettingsButtonGeometry> {
    if viewport_width <= 0.0 || header_height <= 0.0 || backing_scale <= 0.0 {
        return None;
    }
    let icon_size = SETTINGS_BUTTON_SIZE_PT * backing_scale;
    let hit_size = SETTINGS_BUTTON_HIT_PT * backing_scale;
    #[cfg(windows)]
    let right_inset = (WIN_CAPTION_TOTAL_W_PT + 10.0) * backing_scale;
    #[cfg(not(windows))]
    let right_inset = SETTINGS_BUTTON_RIGHT_INSET_PT * backing_scale;
    let icon_x = (viewport_width - right_inset - icon_size).max(0.0);
    let icon_y = ((header_height - icon_size) / 2.0).max(0.0);
    let hit_x =
        (icon_x - (hit_size - icon_size) / 2.0).clamp(0.0, (viewport_width - hit_size).max(0.0));
    let hit_y =
        (icon_y - (hit_size - icon_size) / 2.0).clamp(0.0, (header_height - hit_size).max(0.0));
    Some(SettingsButtonGeometry {
        icon: [icon_x, icon_y, icon_size, icon_size],
        hit: [hit_x, hit_y, hit_size, hit_size],
    })
}

fn settings_button_alpha(from: f32, hovered: bool, start: Option<f64>, now: f64) -> f32 {
    let target = if hovered {
        SETTINGS_BUTTON_HOVER_INK_ALPHA
    } else {
        SETTINGS_BUTTON_INK_ALPHA
    };
    let progress = start.map_or(1.0, |start| {
        crate::motion::ease_in_out_cubic(
            ((now - start) / SETTINGS_BUTTON_HOVER_FADE_SECONDS).clamp(0.0, 1.0),
        ) as f32
    });
    from + (target - from) * progress
}

fn settings_update_badge_geometry(glyph: [f64; 4], backing_scale: f64) -> [f64; 4] {
    let diameter = SETTINGS_UPDATE_BADGE_DIAMETER_PT * backing_scale;
    let [x, y, width, _] = glyph;
    let [optical_x, optical_y] = SETTINGS_UPDATE_BADGE_OPTICAL_OFFSET_PX;
    [
        // The real ink bounds avoid both the wide text bearing and the gear itself.
        x + width + SETTINGS_UPDATE_BADGE_GAP_PX + optical_x,
        (y - diameter * 0.25 + optical_y).max(0.0),
        diameter,
        diameter,
    ]
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod settings_button_tests {
    use super::*;

    #[test]
    fn the_header_gear_is_right_aligned_and_its_target_contains_it() {
        let geometry = settings_button_geometry(1200.0, 67.2, 2.0).expect("visible header");
        assert_eq!(geometry.icon[0], 1128.0);
        assert!((geometry.icon[1] - 9.6).abs() < 1e-9);
        assert_eq!(geometry.icon[2..], [48.0, 48.0]);
        assert_eq!(geometry.hit[0], 1124.0);
        assert!((geometry.hit[1] - 5.6).abs() < 1e-9);
        assert_eq!(geometry.hit[2..], [56.0, 56.0]);
        assert!(geometry.contains([1163.0, 33.6]));
        assert!(!geometry.contains([1123.9, 33.6]));
    }

    #[test]
    fn the_header_gear_fade_reaches_each_hover_target() {
        assert_eq!(
            settings_button_alpha(SETTINGS_BUTTON_INK_ALPHA, true, Some(1.0), 1.0),
            SETTINGS_BUTTON_INK_ALPHA,
        );
        assert!(
            (settings_button_alpha(SETTINGS_BUTTON_INK_ALPHA, true, Some(1.0), 1.125) - 0.53).abs()
                < 1e-6
        );
        assert_eq!(
            settings_button_alpha(SETTINGS_BUTTON_INK_ALPHA, true, Some(1.0), 1.25),
            SETTINGS_BUTTON_HOVER_INK_ALPHA,
        );
        assert_eq!(
            settings_button_alpha(SETTINGS_BUTTON_HOVER_INK_ALPHA, false, Some(1.0), 1.25),
            SETTINGS_BUTTON_INK_ALPHA,
        );
    }

    #[test]
    fn the_update_badge_sits_on_the_gears_upper_right_edge() {
        let badge = settings_update_badge_geometry([100.0, 24.0, 32.0, 32.0], 2.0);
        assert_eq!(badge[0], 123.5);
        assert!((badge[1] - 23.0).abs() < 1e-9);
        assert_eq!(badge[2..], [12.0, 12.0]);
    }
}

impl Renderer {
    /// The app-owned top strip where header controls live. AppKit may reserve a taller
    /// `contentLayoutRect` for native tabs, but that extension belongs to terminal
    /// content avoidance, not to the controls already positioned above the tab strip.
    fn header_control_height(&self) -> f64 {
        let own = crate::grid::CHROME_TOP_POINTS * self.layout.ui_scale * self.layout.scale;
        own.min(self.layout.chrome_top)
    }

    /// Rebuilds the overlay's geometry, but only when it has actually changed.
    ///
    /// The generation is bumped on the rebuild, not on the call: a panel sitting open
    /// with a settled selection leaves every slot holding the generation it already has,
    /// and [`InstanceRing::sync`](crate::text) returns without writing a byte.
    pub(super) fn rebuild_overlay_layer(&mut self, now: f64) {
        let overlay_revision = self.overlay.revision();
        if overlay_revision == self.cached_overlay_revision && !self.chrome_dirty {
            return;
        }
        self.cached_overlay_revision = overlay_revision;
        // Bumped, not assigned from `overlay_revision`: the status bar and input dock
        // rebuild `self.top` on their own triggers the overlay's revision knows nothing
        // about, and `InstanceRing::sync`'s per-slot generation check needs a value that
        // actually changes on every real rebuild to know a re-upload is due.
        self.top_generation = self.top_generation.wrapping_add(1);
        self.top.clear();

        let atlas = Rc::clone(&self.atlas_handle.atlas);
        let mut atlas = atlas.borrow_mut();

        #[cfg(windows)]
        if self.win_chrome_only {
            self.draw_header_rule(&mut atlas);
            self.chrome_bar_shape_count = self.top.shapes.len();
            self.draw_settings_button(&mut atlas);
            self.draw_win_tab_strip(&mut atlas);
            self.draw_win_caption_buttons(&mut atlas);
            self.draw_win_split_dividers(&mut atlas);
            self.chrome_dirty = false;
            self.draw_win_popup(&mut atlas, now);
            self.draw_win_confirm(&mut atlas, now);
            self.draw_win_switcher(&mut atlas, now);
            self.draw_win_rename(&mut atlas, now);
            return;
        }

        // The status bar, header rule, and dock are chrome, not overlay content — they
        // draw on every rebuild regardless of whether a panel is open, so they sit
        // outside the `is_visible` check below that gates the overlay's own geometry.
        self.draw_header_rule(&mut atlas);
        self.draw_status_bar(&mut atlas);
        // Classic header/status fills are deliberately first and contiguous. The frame
        // encoder can apply destination-alpha-preserving blending to exactly this prefix
        // without a second list, upload, or allocation. Material themes paint both bands
        // in pass 0, so their prefix is empty.
        self.chrome_bar_shape_count = self.top.shapes.len();
        self.draw_settings_button(&mut atlas);
        #[cfg(windows)]
        self.draw_win_tab_strip(&mut atlas);
        #[cfg(windows)]
        self.draw_win_caption_buttons(&mut atlas);
        self.draw_input_dock(&mut atlas, now);
        self.draw_preedit(&mut atlas);
        self.draw_rail(&mut atlas);
        self.draw_bell_flash(now);
        self.chrome_dirty = false;

        if self.overlay.is_visible() {
            // Four disjoint fields, borrowed at once — no `mem::take` dance, which here
            // would have meant building a whole second `Overlay` (and re-reading the
            // settings file) on every rebuild.
            self.overlay.build(
                &mut atlas,
                &mut self.ui_faces,
                &mut self.top,
                &self.theme,
                self.layout.viewport,
                self.layout.scale,
                self.layout.ui_scale,
                now,
                self.clock.time_ms(),
            );
        }
        #[cfg(windows)]
        self.draw_win_popup(&mut atlas, now);
        #[cfg(windows)]
        self.draw_win_confirm(&mut atlas, now);
        #[cfg(windows)]
        self.draw_win_switcher(&mut atlas, now);
        #[cfg(windows)]
        self.draw_win_rename(&mut atlas, now);
    }

    /// The header band. Draws into `self.top`, the same arbitrary-x chrome layer the
    /// overlay uses, so it needs no second GPU sync path.
    /// The divider under the header band.
    ///
    /// The blueprint lifts the titlebar one surface step above the feed (`--bgUp`) and
    /// closes it with the shared `--line` hairline.
    ///
    /// The design's chrome table gives every rule in this window as
    /// `rgba(255,255,255,.06)`, so this is the same `Kit::rule` the status bar's top
    /// border and the dock's use.
    pub(super) fn draw_header_rule(&mut self, atlas: &mut mt_atlas::Atlas) {
        let scale = self.layout.scale;
        let y = self.layout.chrome_top.round();
        if y <= 0.0 {
            return;
        }
        let width = self.layout.viewport[0];
        let m = self.dock_metrics();
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        // Over a material this band and its hairline are painted by pass 0,
        // in sRGB, where the alpha means what the design says it means. Drawing them
        // here as well would put a second, linear-blended copy on top.
        if self.theme.material.is_some() {
            return;
        }
        kit.push_shape(crate::shape::ShapeInstance {
            origin: [0.0, 0.0],
            size: [width as f32, y as f32],
            radius: 0.0,
            stroke_w: 0.0,
            fill: self.theme.bg_up(),
            stroke_col: 0,
            birth_ms: 0,
            anim: 0,
            square_corners: 0,
        });
        let fill = crate::elements::kit::rule(kit.theme(), 1.0);
        kit.push_shape(crate::shape::ShapeInstance {
            origin: [0.0, y as f32],
            size: [width as f32, (0.5 * scale).max(1.0) as f32],
            radius: 0.0,
            stroke_w: 0.0,
            fill,
            stroke_col: 0,
            birth_ms: 0,
            anim: 0,
            square_corners: 0,
        });
    }

    /// Draws the settings gear over the header in the same subdued ink as the Settings
    /// screen's `saved on change` note.
    fn draw_settings_button(&mut self, atlas: &mut mt_atlas::Atlas) {
        if !self.header_controls_visible {
            return;
        }
        let Some(geometry) = settings_button_geometry(
            self.layout.viewport[0],
            self.header_control_height(),
            self.layout.scale,
        ) else {
            return;
        };
        let ink = Role::Fg.at(
            &self.theme,
            self.settings_button_ink_alpha(self.clock.now()),
        );
        let badge_visible = self.settings_update_available;
        let badge_scale = self.layout.scale;
        let badge_color = mt_core::UPDATE_BADGE;
        let m = self.dock_metrics();
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        let (baseline, line_height) = kit.text_metrics(
            SETTINGS_BUTTON_SIZE_PT,
            crate::elements::kit::WEIGHT_REGULAR,
        );
        let glyph_width = kit.text_width(
            SETTINGS_BUTTON_GLYPH,
            SETTINGS_BUTTON_SIZE_PT,
            crate::elements::kit::WEIGHT_REGULAR,
        );
        let [x, y, width, height] = geometry.icon;
        let glyph_pen_x = x + (width - glyph_width) / 2.0;
        let glyph_pen_y = y + (height - line_height) / 2.0 + baseline;
        let glyph_bounds = kit.text_glyph_bounds(
            '\u{2699}',
            [glyph_pen_x, glyph_pen_y],
            SETTINGS_BUTTON_SIZE_PT,
            crate::elements::kit::WEIGHT_REGULAR,
        );
        kit.text(
            SETTINGS_BUTTON_GLYPH,
            [glyph_pen_x, glyph_pen_y],
            SETTINGS_BUTTON_SIZE_PT,
            crate::elements::kit::WEIGHT_REGULAR,
            ink,
        );
        if let (Some(glyph), true) = (glyph_bounds, badge_visible) {
            let [x, y, width, height] = settings_update_badge_geometry(glyph, badge_scale);
            kit.push_shape(crate::shape::ShapeInstance {
                origin: [x as f32, y as f32],
                size: [width as f32, height as f32],
                radius: (width / 2.0) as f32,
                stroke_w: 0.0,
                fill: badge_color,
                stroke_col: 0,
                birth_ms: 0,
                anim: 0,
                square_corners: 0,
            });
        }
    }

    /// Whether a device-pixel point lands in the Settings gear's enlarged hit target.
    pub fn settings_button_hit_test(&self, point: [f64; 2]) -> bool {
        if !self.header_controls_visible {
            return false;
        }
        settings_button_geometry(
            self.layout.viewport[0],
            self.header_control_height(),
            self.layout.scale,
        )
        .is_some_and(|geometry| geometry.contains(point))
    }

    /// Exposes header-control ownership to the AppKit lifecycle probe without deriving
    /// it from a sampled pixel or duplicating renderer state in the view.
    #[doc(hidden)]
    pub fn header_controls_visible(&self) -> bool {
        self.header_controls_visible
    }

    /// Sets the header gear's hover target and arms the finite 170 ms fade.
    pub fn set_settings_button_hovered(&mut self, hovered: bool, now: f64) {
        if self.settings_button_hovered == hovered {
            return;
        }
        // A re-entry can happen before the previous fade lands. Starting from the value
        // currently on screen, rather than either endpoint, keeps that reversal smooth.
        self.settings_button_hover_from = self.settings_button_ink_alpha(now);
        self.settings_button_hovered = hovered;
        self.settings_button_hover_start = self.motion_enabled.then_some(now);
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
        if self.motion_enabled {
            self.pacer
                .note_animation(now, SETTINGS_BUTTON_HOVER_FADE_SECONDS);
        }
    }

    /// Applies Sparkle's last update-check result to the header without keeping a frame
    /// loop alive. The caller wakes exactly one frame so an unfocused terminal updates too.
    pub fn set_settings_update_available(&mut self, available: bool, now: f64) {
        if self.settings_update_available == available {
            return;
        }
        self.settings_update_available = available;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    fn settings_button_ink_alpha(&self, now: f64) -> f32 {
        settings_button_alpha(
            self.settings_button_hover_from,
            self.settings_button_hovered,
            self.settings_button_hover_start,
            now,
        )
    }

    /// Rebuilds chrome only while the finite hover fade is alive, including its final
    /// endpoint frame. The display link then goes back to its normal idle pacing.
    pub(super) fn advance_settings_button_hover_fade(&mut self, now: f64) {
        let Some(start) = self.settings_button_hover_start else {
            return;
        };
        self.chrome_dirty = true;
        if now - start >= SETTINGS_BUTTON_HOVER_FADE_SECONDS {
            self.settings_button_hover_start = None;
        }
    }

    /// Shared by [`Self::draw_rail`] (paint) and [`Self::rail_hit_rect`]/
    /// [`Self::rail_drag_to`] (hit-test and drag) — one formula, so a click always lands
    /// on the pixel the frame before it actually painted.
    pub(super) fn rail_geometry(&self) -> Option<RailGeometry> {
        let scale = self.layout.scale * self.layout.ui_scale;
        let viewport = self.layout.viewport;
        let rows = f64::from(self.layout.rows);

        // The same two numbers the design note asks for: first visible row and total
        // rows. `applied_scroll_lines` is whole lines of history revealed above the
        // live screen; `scroll_shift` is the sub-line pixel remainder that same frame
        // is drawn at (RowInfo.y's own float, per `crate::scroll`'s header comment) —
        // reading both is what keeps the thumb tracking the actual picture pixel for
        // pixel instead of snapping once a row. `.max(1.0)` on `cell_h` only guards a
        // layout not yet measured; it is never that small in practice.
        let cell_h = self.layout.cell_h.max(1.0);
        let continuous_scroll = self.applied_scroll_lines as f64 + self.scroll_shift / cell_h;
        let total = (self.scrollback_lines() + rows).max(1.0);
        let view_first = (total - rows - continuous_scroll).max(0.0);
        // The thumb's actual travel range is the scrollable depth (`total - rows`), not
        // the whole buffer: normalizing by `total` left the thumb short of the track's
        // own bottom edge by however many lines make up one screen, which reads as a
        // gap under it at rest.
        let scroll_range = (total - rows).max(0.0);

        let width = (3.0 * scale).max(1.0);
        let inset = 6.0 * scale;
        let top = self.layout.chrome_top + inset;
        let height =
            (viewport[1] - self.layout.chrome_top - self.layout.chrome_bottom - 2.0 * inset)
                .max(0.0);
        if height <= 0.0 {
            return None;
        }

        // Floored at ~24 px or two rows, whichever is larger, or a ten-thousand-line
        // scrollback would shrink it to an unclickable sliver.
        let floor = (24.0 * scale).max(2.0 * cell_h);
        let thumb_h = (height * rows / total).max(floor).min(height);
        let fraction = if scroll_range > 0.0 {
            (view_first / scroll_range).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let thumb_y = top + (height - thumb_h) * fraction;

        Some(RailGeometry {
            x: viewport[0] - inset - width,
            width,
            top,
            height,
            thumb_h,
            thumb_y,
            scroll_range,
        })
    }

    /// The auto-hiding scroll rail — "Scroll Indicator.dc.html" 12a, the picked
    /// direction over the removed `scroll` catalogue entry's gutter+track+marks: a 3 pt
    /// hairline thumb, nothing else, visible only while [`crate::rail::Rail`]'s fade
    /// says so.
    ///
    /// Position and length are read fresh every call and never eased — the design note
    /// is explicit ("never animate the thumb's length"); only `rail.opacity()` is.
    pub(super) fn draw_rail(&mut self, atlas: &mut mt_atlas::Atlas) {
        if self.alt_screen() {
            return;
        }
        let opacity = self.rail.opacity();
        if opacity <= 0.0 {
            return;
        }
        let Some(g) = self.rail_geometry() else {
            return;
        };

        let color =
            crate::elements::kit::with_alpha(Role::Accent.color(&self.theme), opacity as f32);
        let m = self.dock_metrics();
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        kit.push_shape(crate::shape::ShapeInstance {
            origin: [g.x as f32, g.thumb_y as f32],
            size: [g.width as f32, g.thumb_h as f32],
            radius: (g.width / 2.0) as f32,
            stroke_w: 0.0,
            fill: color,
            stroke_col: 0,
            birth_ms: 0,
            anim: 0,
            square_corners: 0,
        });
    }

    /// Device-pixel `(x, y, w, h)` hit rect for the rail's thumb, padded 6 pt on every
    /// side — a 3 pt-wide hairline is not a real target otherwise. `None` only for
    /// alt-screen, where there is no rail at all.
    ///
    /// Deliberately **not** gated on `rail.opacity() > 0.0`: the rail auto-hides ~0.9 s
    /// after the last scroll (`rail::HIDE_AFTER`), so a hit-test that required current
    /// visibility would make the thumb ungrabbable outside that window — which is most
    /// of the time. A click here is itself the reveal; `rail_begin_drag` pins opacity
    /// at 1 for the duration, so grabbing a hidden rail is exactly how it says "here".
    pub fn rail_hit_rect(&self) -> Option<(f64, f64, f64, f64)> {
        if self.alt_screen() {
            return None;
        }
        let g = self.rail_geometry()?;
        let pad = 6.0 * self.layout.scale * self.layout.ui_scale;
        Some((
            g.x - pad,
            g.thumb_y - pad,
            g.width + 2.0 * pad,
            g.thumb_h + 2.0 * pad,
        ))
    }

    /// Whether a device-pixel point falls inside [`Self::rail_hit_rect`].
    pub fn rail_hit_test(&self, point: [f64; 2]) -> bool {
        self.rail_hit_rect().is_some_and(|(x, y, w, h)| {
            point[0] >= x && point[0] < x + w && point[1] >= y && point[1] < y + h
        })
    }

    /// The thumb's own device-pixel `(x, y, w, h)` — unpadded, unlike
    /// [`Self::rail_hit_rect`]. For resolving exactly where within the thumb a
    /// successful hit-test landed, so a drag can preserve that offset.
    pub fn rail_thumb_rect(&self) -> Option<(f64, f64, f64, f64)> {
        if self.alt_screen() {
            return None;
        }
        let g = self.rail_geometry()?;
        Some((g.x, g.thumb_y, g.width, g.thumb_h))
    }

    /// Starts a thumb drag: pins the rail visible regardless of the hide timer.
    ///
    /// Without this, holding the pointer still mid-drag — or dragging into either
    /// clamped end, where `scroll_drag` sees a sub-epsilon delta and never calls
    /// `rail.note_scroll` — lets the rail fade out from under a cursor that is still
    /// holding the mouse button down on it.
    pub fn rail_begin_drag(&mut self, now: f64) {
        self.rail.set_dragging(true, now);
        self.pacer.note_activity(now);
        self.chrome_dirty = true;
    }

    /// Ends a thumb drag. The hide timer restarts from `now` rather than the rail
    /// vanishing on the spot — releasing the mouse is itself still a gesture.
    pub fn rail_end_drag(&mut self, now: f64) {
        self.rail.set_dragging(false, now);
        self.pacer.note_activity(now);
        self.chrome_dirty = true;
    }

    /// Drags the thumb's top edge to `desired_top` (device pixels) — the caller has
    /// already resolved the pointer's offset within the thumb, so the grab point does
    /// not jump under the cursor the way a naive "thumb follows the pointer" would.
    ///
    /// Goes through [`Self::scroll_drag`] rather than a direct jump: same dead-zone
    /// clamp, same `chrome_dirty` wiring a trackpad gesture gets, because a thumb drag
    /// *is* a trackpad gesture with an inverted mapping. Returns whether the viewport
    /// actually moved — opacity no longer depends on this call actually moving anything
    /// (see [`Self::rail_begin_drag`]), so a caller does not need to treat `false`
    /// specially.
    pub fn rail_drag_to(&mut self, desired_top: f64, now: f64) -> bool {
        let Some(g) = self.rail_geometry() else {
            return false;
        };
        let travel = (g.height - g.thumb_h).max(1.0);
        let fraction = ((desired_top - g.top) / travel).clamp(0.0, 1.0);
        // Inverse of `rail_geometry`'s own `view_first = fraction * scroll_range` and
        // `continuous_scroll = scroll_range - view_first`.
        let target_scroll = g.scroll_range * (1.0 - fraction);
        let cell_h = self.layout.cell_h.max(1.0);
        let current_scroll = self.applied_scroll_lines as f64 + self.scroll_shift / cell_h;
        self.scroll_drag(target_scroll - current_scroll, now)
    }

    pub(super) fn draw_status_bar(&mut self, atlas: &mut mt_atlas::Atlas) {
        if self.alt_screen() {
            return;
        }
        let (top, height) = self.layout.status_bar_band();
        let rect = crate::elements::kit::Rect {
            x: 0.0,
            y: top,
            w: self.layout.viewport[0],
            h: height,
        };
        let (path, virtual_env) = status_context(&self.status_bar_cwd);
        let model = crate::elements::statusbar::SessionStatus {
            virtual_env,
            path,
            branch: &self.git_status.branch,
            added: self.git_status.added,
            modified: self.git_status.modified,
            untracked: self.git_status.untracked,
            ahead: self.git_status.ahead,
            stashes: self.git_status.stashes,
        };
        let m = crate::elements::kit::Metrics::new(
            self.layout.scale * self.layout.ui_scale,
            6.0 * self.layout.scale,
            16.0 * self.layout.scale,
        )
        .with_device_scale(self.layout.scale)
        .with_zoom(self.layout.ui_scale);
        let motion = crate::elements::statusbar::StatusMotion {
            enabled: self.motion_enabled,
            path: self.motion.status_path,
            counters: self.motion.status_counters,
            reflow: self.motion.status_reflow,
            scale: self.motion.scale,
            now_ms: self.clock.time_ms(),
        };
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        crate::elements::statusbar::draw(
            &mut kit,
            rect,
            &model,
            &mut self.status_bar_cache,
            motion,
        );
    }

    /// `R9h-01`'s `visual` bell: one quad, stroked, around the whole window.
    ///
    /// **One instance and no fill.** `ShapeInstance` already draws a stroke band inside its
    /// own rectangle (`shape.metal`'s `strokeA` term), so an edge flash is a window-sized
    /// rect with a transparent `fill` and the accent in `stroke_col` — no second shape, no
    /// new geometry, and nothing at all in the ring while no bell is ringing.
    ///
    /// Pushed **last** into `self.top`, so it sits over the status bar and the dock: it is
    /// the window that is flashing, not the feed.
    pub(super) fn draw_bell_flash(&mut self, now: f64) {
        let Some(started) = self.bell_flash_started else {
            return;
        };
        let Some(alpha) = bell_flash_alpha(now - started) else {
            return;
        };
        let band = (BELL_FLASH_BAND_PT * self.layout.scale).max(1.0);
        self.top.shapes.push(ShapeInstance {
            // Inset by half the band so the whole width lands inside the drawable: the
            // stroke straddles the rectangle's own boundary.
            origin: [(band * 0.5) as f32, (band * 0.5) as f32],
            size: [
                (self.layout.viewport[0] - band).max(0.0) as f32,
                (self.layout.viewport[1] - band).max(0.0) as f32,
            ],
            radius: 0.0,
            stroke_w: band as f32,
            // Transparent: `base.a` is 0, so the fill term contributes nothing and only
            // the band is painted.
            fill: 0,
            stroke_col: crate::elements::kit::with_alpha(
                Role::Accent.color(&self.theme),
                alpha as f32,
            ),
            birth_ms: 0,
            // The ramp is on the CPU — see `Renderer::bell_flash_started` for why.
            anim: 0,
            square_corners: crate::shape::corners::ALL,
        });
    }

    /// Draws uncommitted IME text at the same caret rectangle AppKit uses for its
    /// candidate window. This is deliberately chrome-layer geometry: committing it is
    /// the only operation allowed to mutate terminal input or cursor coordinates.
    pub(super) fn draw_preedit(&mut self, atlas: &mut mt_atlas::Atlas) {
        if self.preedit.is_empty() {
            return;
        }
        let caret = self.input_method_rect();
        let metrics = Metrics::new(self.layout.scale, self.layout.cell_w, self.layout.cell_h)
            .with_device_scale(self.layout.scale);
        let baseline = caret[1] + self.layout.baseline;
        let width = {
            let mut kit = Kit::new(
                atlas,
                &mut self.ui_faces,
                &mut self.top,
                &self.theme,
                metrics,
            );
            kit.body(
                &self.preedit,
                [caret[0], baseline],
                Role::Fg.color(&self.theme),
            )
        };
        if width > 0.0 {
            self.top.shapes.push(ShapeInstance {
                origin: [
                    caret[0] as f32,
                    (caret[1] + caret[3] - self.layout.rule_thickness) as f32,
                ],
                size: [width as f32, self.layout.rule_thickness.max(1.0) as f32],
                radius: 0.0,
                stroke_w: 0.0,
                fill: Role::Accent.color(&self.theme),
                stroke_col: 0,
                birth_ms: 0,
                anim: 0,
                square_corners: 1,
            });
        }
    }

    /// Keeps the dead-session footer text in step with the session, and does
    /// nothing at all the rest of the time.
    ///
    /// Alive: one `is_some_and` over a `bool` field and one `Option::is_some`, both on
    /// values already in cache, and no allocation — this is the cost the footer imposes
    /// on every ordinary frame for the whole life of a session.
    ///
    /// It runs at all rather than being a one-shot on the transition because the two
    /// facts arrive apart: `child_exited` latches on the reader's EOF, which usually
    /// beats `waitpid`, so the status turns up a pump or two later and the strings have
    /// to be rebuilt around it. That is at most twice per session.
    pub(super) fn sync_exit_footer(&mut self, now: f64) {
        if !self.session_dead() {
            // Not an `else`: this is also how a restarted session drops the footer, and
            // it must run before anything can read a stale one.
            if self.exit_footer.is_some() {
                self.exit_footer = None;
                self.chrome_dirty = true;
            }
            return;
        }
        let status = self.session.as_ref().and_then(mt_core::Session::child_exit);
        if self
            .exit_footer
            .as_ref()
            .is_some_and(|f| f.status == status)
        {
            return;
        }
        let shell = shell_name();
        let (lead, failure) = crate::elements::exit_footer::label(
            crate::elements::exit_footer::shell_leaf(&shell),
            status,
        );
        self.exit_footer = Some(ExitFooterText {
            lead,
            failure,
            status,
        });
        self.chrome_dirty = true;
        // The child dying is the last thing that will ever happen in this window, and
        // nothing else will wake the pacer afterwards — without this the footer would
        // wait for a mouse move to be drawn.
        self.pacer.note_activity(now);
    }

    /// The dead-session footer. Draws into the band the dock has vacated, from strings
    /// `sync_exit_footer` built when the child went: no formatting and no allocation
    /// here, however often `chrome_dirty` brings the layer round.
    pub(super) fn draw_exit_footer(&mut self, atlas: &mut mt_atlas::Atlas) {
        // Computed before the borrows below take `self`'s fields apart, exactly as
        // `draw_input_dock` does with the same two.
        let (top, height) = self.layout.card_band();
        let m = self.dock_metrics();
        let Some(footer) = &self.exit_footer else {
            return;
        };
        let rect = crate::elements::kit::Rect {
            x: 0.0,
            y: top,
            w: self.layout.viewport[0],
            h: height,
        };
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        crate::elements::exit_footer::draw(
            &mut kit,
            rect,
            &crate::elements::exit_footer::ExitFooter {
                lead: &footer.lead,
                failure: &footer.failure,
            },
        );
    }

    /// The input dock. Draws into `self.top`, same as `draw_status_bar` and the overlay
    /// panels — the arbitrary-x chrome layer needs no second GPU sync path per element.
    pub(super) fn draw_input_dock(&mut self, atlas: &mut mt_atlas::Atlas, now: f64) {
        // Spawn failure has no PTY that can paint an explanation. Reuse the dead-session
        // footer band so the themed frame stays intact and the tab gives a concrete,
        // readable recovery action instead of presenting a false empty terminal.
        if let Some(error) = self.startup_error.as_deref() {
            self.dock_geometry = None;
            self.dock_selection = None;
            let (top, height) = self.layout.card_band();
            let rect = crate::elements::kit::Rect {
                x: 0.0,
                y: top,
                w: self.layout.viewport[0],
                h: height,
            };
            let m = self.dock_metrics();
            let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
            crate::elements::exit_footer::draw(
                &mut kit,
                rect,
                &crate::elements::exit_footer::ExitFooter {
                    lead: "",
                    failure: error,
                },
            );
            return;
        }
        // The dead-session footer takes the band the moment the dock's meaning expires. Checked
        // before `dock_is_input`, not after: the shell's last reported edit line outlives
        // the shell, so the dock would happily go on drawing a chevron and a caret
        // inviting input into a process that is not there.
        if self.exit_footer.is_some() {
            // No geometry, so the shared caret has nothing to travel to — the same reason
            // the branch below clears it.
            self.dock_geometry = None;
            self.dock_selection = None;
            self.draw_exit_footer(atlas);
            return;
        }
        // `Pending` is a real input surface backed by bounded typeahead: draw the exact
        // empty dock before the PTY exists — chevron, §6's hint and caret, at the geometry
        // they will keep — so the shell's first report changes *content* and nothing else,
        // which `the_first_edit_line_report_changes_nothing_in_an_empty_dock` asserts. Not
        // drawn at all when it is not the input surface: `nvim` gets the window and the
        // cursor, and that band has gone back to the grid. A real report always wins, in
        // direct-model tests and before `poll_session` records the transition. Three readers
        // keep the flag: §6's hint (`Dock::screen_in_use`), Decay, and C2, which it exempts
        // only where rows that owned input outlive that ownership.
        let pending = self.dock_startup.pending() && !self.dock_is_input();
        let screen_in_use = self.startup_screen_in_use(pending);
        if !self.dock_surface_visible() {
            self.dock_geometry = None;
            self.dock_selection = None;
            return;
        }
        // C2. The dock is about to draw the edit line; `pin_input_card` was supposed to
        // have hidden the shell's own echo of it. It only does that inside a row rebuild,
        // so if the buffer was built while the dock did not own input, both copies are on
        // screen. Behind `debug_assertions`, which is every `cargo test` — the counters
        // themselves are always compiled, the assertions over them are not.
        debug_assert!(
            pending || !self.rows_are_stale(),
            "the dock is drawing the edit line over rows built without it, so the shell's \
             echo is still visible underneath — see C2 and af4e1af"
        );
        // Computed before the borrows below, which take `self`'s fields apart.
        let (top, height) = self.layout.card_band();
        let rect = crate::elements::kit::Rect {
            x: 0.0,
            y: top,
            w: self.layout.viewport[0],
            h: height,
        };
        let m = self.dock_metrics();

        let (command, shell_cursor, shell_suggestion) =
            self.session.as_ref().map_or(("", 0, ""), dock_command);
        // A selection's active boundary is the editor caret. Window the command around
        // that boundary as well, or a reversed drag on a long input can move the caret
        // outside the slice the dock actually draws. The shell cursor remains separate:
        // it is synchronized once on mouse-up and remains the authority for PTY editing.
        let selection_head = self.dock_selection_head();
        let cursor = selection_head.unwrap_or(shell_cursor);
        // Echo and completion belong to the shell cursor. Showing either at the local
        // selection head would attach shell-owned decoration to a position it never
        // reported, so active selection suppresses both until it is dismissed.
        let suggestion = selection_head.map_or_else(
            || dock_suggestion(shell_suggestion, self.native_suggestion),
            |_| "",
        );
        let echo = selection_head.is_none().then_some(self.dock_echo).flatten();
        let selection = self.dock_selection.map(DockSelection::ordered);
        let now_ms = self.clock.time_ms();

        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        let geometry = crate::elements::dock::draw(
            &mut kit,
            rect,
            &crate::elements::dock::Dock {
                screen_in_use,
                command,
                cursor,
                suggestion,
                now_ms: self.dock_keypress_birth_ms,
                echo,
                typed: &self.dock_typed,
                selection,
            },
        );
        self.dock_geometry = Some(geometry);
        self.dock_caret_birth_ms = now_ms;
        if !pending {
            self.spawn_input_decay(atlas, &geometry, now_ms, now);
        }
    }

    /// Hands the dock's band, or the window's padding, to the program — or takes them
    /// back — as the session state moves.
    ///
    /// The band is 48 pt of the window. Holding it back while `nvim` is up would leave a
    /// dead strip along the bottom and give the program two fewer rows than the window
    /// can show, for a surface that is not on screen — so the grid reclaims it, and the
    /// child is told, exactly as a window resize tells it. The padding goes the same way,
    /// on its own axis.
    ///
    /// The comparison is against the mode the layout was built with rather than a cached
    /// flag beside it, and rather than measuring the reserved bands back out: two
    /// independent axes leave no signature one distance can carry.
    /// Returns whether the buffer was **rewrapped** — the columns changed, so the same
    /// content came back as a different number of lines. That is a different kind of
    /// movement from output arriving, and §2's lift must not try to slide it.
    ///
    /// Reserving or reclaiming the dock's band changes only the row count, and this
    /// happens on **every command**: the band is held while the dock owns input and given
    /// back while a program runs. A rows-only change does move content — fewer rows means
    /// the bottom anchor gives some up — and that motion is the lift's to smooth.
    ///
    /// Entering or leaving the alternate screen changes the columns as well, so it is a
    /// rewrap and takes no lift. Nothing animates it, and that is the right answer: a
    /// full-screen program taking the window over replaces every cell on it, and sliding
    /// the buffer it is replacing would animate a relationship that does not exist.
    pub(super) fn sync_chrome(&mut self) -> bool {
        let wanted = self.chrome_wanted();
        if wanted == self.layout.chrome {
            return false;
        }
        let viewport = self.layout.viewport;
        let layout = GridLayout::session_with_header_insets(
            &self.atlas(),
            viewport[0],
            viewport[1],
            wanted,
            self.ui_zoom,
            self.header_visible,
            self.header_insets(),
        );
        let rewrapped = layout.cols != self.layout.cols;
        write_column_buckets(&layout, &mut self.column_buckets);
        self.layout = layout;
        self.mark_dirty();
        self.chrome_dirty = true;
        let size = self.win_size();
        // Not one geometry change: `chrome_wanted` flips whenever the dock band changes
        // hands — which is every command — and on every alternate-screen transition, so
        // this runs mid-drag. Forcing the full pass here rewrapped the whole scrollback on
        // the `setFrameSize:` path and sent a primary child the SIGWINCH the drag exists
        // to withhold. Same policy as `flush_pty_resize`; the layout just changed, so
        // `stale` is true by construction.
        let live = self.live_resizing;
        let alternate = self
            .session
            .as_ref()
            .is_some_and(|session| session.is_alternate_screen());
        let notify = should_notify_child(live, self.pty_resize_pending, true, alternate);
        self.resize_session(size, live, notify);
        // A live pass was bounded, so mouse-up still owes the unbounded one. Without this
        // the grid already matches by then and `should_resize_pty` declines it for good.
        self.pty_resize_pending = self.pty_resize_pending || live;
        rewrapped
    }

    /// The dock's caret as a cell, for the shared `Cursor` to travel to.
    ///
    /// The column is the caret's offset in the dock's own character cells, which
    /// `elements::dock::window` has already worked out; the row is the dock's row, which
    /// is off the end of the grid and is what keeps the two caret positions from being
    /// confused for one another.
    pub(super) fn dock_caret_cell(&self) -> Option<(u16, u16)> {
        let geometry = self.dock_geometry?;
        let col = (geometry.caret_cells.round().max(0.0) as u32).min(u32::from(u16::MAX));
        Some((col as u16, self.layout.rows))
    }

    /// Whether the dock is the input surface right now — see [`dock_owns_input`].
    ///
    /// The renderer's own view of it, so the four places that need the answer cannot
    /// each derive it slightly differently again.
    /// The caret's shape. A program's `DECSCUSR` wins over the user's setting, and
    /// `None` means it has no opinion — which is why the model stores an `Option`.
    pub(super) fn resolved_cursor_shape(&self) -> CursorShape {
        self.session
            .as_ref()
            .and_then(|s| s.cursor_shape())
            .map_or(self.cursor_shape, |asked| match asked {
                mt_core::CursorShape::Block => CursorShape::Block,
                mt_core::CursorShape::Underline => CursorShape::Underline,
                mt_core::CursorShape::Bar => CursorShape::Bar,
            })
    }

    /// The caret's blink. Same override rule as [`Self::resolved_cursor_shape`]: a
    /// program's `DECSCUSR` wins over the user's Typography setting, and `None` means
    /// it has no opinion.
    pub(super) fn resolved_cursor_blink(&self) -> bool {
        self.session
            .as_ref()
            .and_then(|s| s.cursor_blink())
            .unwrap_or(self.cursor_blink)
    }

    /// The model's raw `cursor_blink`, unmerged with the user's own setting — so a
    /// test can tell "DECSCUSR asked for solid" apart from "nothing has asked".
    #[doc(hidden)]
    pub fn cursor_blink_for_test(&self) -> Option<bool> {
        self.session.as_ref().and_then(|s| s.cursor_blink())
    }

    pub(super) fn dock_is_input(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| dock_owns_input(s, s.semantic_phase()))
    }

    /// Whether AppKit should treat the dock band as a live editable text surface.
    #[must_use]
    pub fn input_dock_active(&self) -> bool {
        self.dock_is_input()
    }

    /// Whether the Input Dock's current state has shell- or terminal-owned ghost text.
    /// The opt-in end-to-end driver samples this only between presented input events.
    #[doc(hidden)]
    pub fn input_dock_has_suggestion_for_test(&self) -> bool {
        if !self.dock_is_input() {
            return false;
        }
        let shell = self
            .session
            .as_ref()
            .map_or("", |session| dock_command(session).2);
        !dock_suggestion(shell, self.native_suggestion).is_empty()
    }

    /// Whether the visual dock surface, including its one shared caret, is on screen.
    /// This is broader than [`Self::dock_is_input`] only during predicted zsh startup;
    /// row hiding, selection and terminal ownership continue to use the narrower truth.
    pub(super) fn dock_surface_visible(&self) -> bool {
        self.layout.chrome.dock && (self.dock_startup.pending() || self.dock_is_input())
    }

    /// Whether a full-screen program owns the screen right now.
    ///
    /// Deliberately not folded into [`dock_owns_input`]: that predicate is false during
    /// every ordinary command's output as well, and the padding must not follow it.
    pub(super) fn alt_screen(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.is_alternate_screen())
    }

    /// Whether the child is gone. By design the window stays, the buffer
    /// stays, and a dim footer says so.
    pub(super) fn session_dead(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.child_exited)
    }

    /// Whether the caret is present but not where typing goes — drawn at `--d3` instead of
    /// the accent, and not blinking.
    ///
    /// Two ways to be in that state and they are the same state: a modal surface holds
    /// keyboard focus over this pane, or another pane of the split holds it. The second is
    /// what a split needed: every pane draws a caret, and three accented blinking carets
    /// say typing goes to all three.
    pub(super) fn caret_is_parked(&self) -> bool {
        self.overlay.is_visible() || !self.pane_focused
    }

    /// Tells this pane whether it holds the window's keyboard focus, and answers whether
    /// that was news.
    ///
    /// The caller wakes the pacer on `true` and nothing on `false`: the caret changes over
    /// cells that are already uploaded, so no other part of the frame would ask for the
    /// repaint that shows it — and a pane told what it already knew must not buy a frame,
    /// or an unfocused split holds frames open for a caret that is not even blinking.
    ///
    /// `true` by default. A window that was never split never calls this, and looks
    /// exactly as it did before it existed.
    pub fn set_pane_focused(&mut self, focused: bool, now: f64) -> bool {
        if self.pane_focused == focused {
            return false;
        }
        // Read before the flip: this is where the wash *is*, which is where the fade has
        // to start from. Snapping to the depth it was heading for is what makes a held
        // `⌘]` strobe.
        self.focus_fade_from = self.wash_alpha(now);
        self.pane_focused = focused;
        // Under Reduce Motion the cue arrives whole. It carries
        // information — which pane takes the keys — so it is never dropped, only the
        // travel is.
        self.focus_fade_start = self.motion_enabled.then_some(now);
        // `wake_once` rather than `note_activity`: the pane that just lost focus is
        // typically the one about to sit in `Suspended`, which `note_activity` does not
        // buy a frame out of.
        self.pacer.wake_once(now);
        // And `wake_once` buys one frame, which is one of the twelve the fade needs.
        // `note_animation` is what holds the pane Active for the rest of them.
        //
        // Belt and braces today: `wake_once` also sets `last_activity`, and the pacer
        // stays Active for `IDLE_AFTER` = 400 ms after that, which already covers a
        // 200 ms fade. This is the declaration that keeps the fade whole if either
        // constant moves — the length of an animation is not the idle timeout's job to
        // know.
        if self.motion_enabled {
            self.pacer.note_animation(now, FOCUS_FADE_SECONDS);
        }
        true
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn unfocused_wash_alpha_for_test(&self, now: f64) -> f32 {
        self.wash_alpha(now)
    }

    /// How deep the wash is right now: [`UNFOCUSED_WASH`] on a settled unfocused pane,
    /// `0.0` on a settled focused one, and the eased point between them while the
    /// keyboard is changing hands.
    pub(super) fn wash_alpha(&self, now: f64) -> f32 {
        let target = if self.pane_focused {
            0.0
        } else {
            UNFOCUSED_WASH
        };
        let p = fade_progress(self.focus_fade_start, now);
        self.focus_fade_from + (target - self.focus_fade_from) * p
    }

    /// The wash an unfocused split wears, or `None` once a focused pane has finished
    /// fading out of one.
    ///
    /// One quad the size of the pane, in the pane's **own** background: the content is
    /// mixed toward the colour it already sits on, so nothing shifts hue and a light
    /// theme is lightened rather than blackened. Normally both a flat theme and a
    /// material land in the drawable premultiplied by `window_opacity`, so the fill is
    /// premultiplied the same way. With opaque bars, however, the body and status band
    /// have different destination alphas; that state uses the destination-alpha-scaled
    /// pipeline and supplies straight RGB instead.
    ///
    /// The alpha the fill carries never reaches the drawable: `Blend::KeepAlpha` keeps
    /// the destination's, which is what stops a translucent window's unfocused pane from
    /// turning solid.
    #[cfg(test)]
    pub(super) fn unfocused_wash(&self, viewport: [f32; 2], now: f64) -> Option<CursorQuad> {
        self.unfocused_wash_for_frame(viewport, now)
            .map(|(quad, _)| quad)
    }

    /// Builds the wash and resolves its blend mode only after confirming this pane owes
    /// the draw. The focused single-pane hot path therefore never inspects screen mode.
    pub(super) fn unfocused_wash_for_frame(
        &self,
        viewport: [f32; 2],
        now: f64,
    ) -> Option<(CursorQuad, bool)> {
        // Depth, not focus: the pane that just *took* the keyboard still owes 200 ms of
        // fading out, and both panes stop paying for the pass the moment it lands. A
        // settled focused pane reaches exactly 0.0 — `from + (0 - from) * 1.0` — so this
        // needs no epsilon.
        let alpha = self.wash_alpha(now);
        if alpha <= 0.0 {
            return None;
        }
        let scale_to_destination_alpha = self.unfocused_wash_scales_to_destination_alpha();
        let bg = self.clear_srgb;
        let a = if scale_to_destination_alpha {
            1.0
        } else {
            self.window_opacity as f32
        };
        let header = self.layout.chrome_top.round() as f32;
        let height = (viewport[1] - header).max(0.0);
        if height <= 0.0 {
            return None;
        }
        let quad = CursorQuad {
            origin: [0.0, header],
            size: [viewport[0], height],
            color: [
                srgb_to_linear(bg[0]) as f32 * a,
                srgb_to_linear(bg[1]) as f32 * a,
                srgb_to_linear(bg[2]) as f32 * a,
                alpha,
            ],
        };
        Some((quad, scale_to_destination_alpha))
    }

    /// Whether the unfocused wash crosses regions with different destination alpha.
    /// Alternate-screen sessions have no status bar, so their pane is uniform even
    /// when `Transparent bars` is off and stays on the original pipeline.
    #[inline]
    pub(super) fn unfocused_wash_scales_to_destination_alpha(&self) -> bool {
        !self.transparent_bars && self.window_opacity < 1.0 && !self.alt_screen()
    }

    /// Leading classic chrome shapes that need destination-alpha-preserving blending.
    /// Opaque windows and opaque bars stay on the original single-draw path.
    pub(super) fn translucent_classic_bar_shapes(&self) -> usize {
        if self.theme.material.is_none() && self.chrome_alpha() < 1.0 {
            self.chrome_bar_shape_count
        } else {
            0
        }
    }

    /// The chrome the current session state calls for.
    ///
    /// The shell keeps the band across ordinary commands. Only a program that owns raw
    /// input on the primary screen — observed by the termios probe, or predicted before
    /// Return once its name has been learned — gets those rows back, so an inline agent
    /// starts at its final geometry without making `ls`, `git`, or other commands
    /// regrid. A session whose shell reports no edit line has no dock to reserve for.
    ///
    /// A dead session is the one case that reserves the band without a dock to put in it:
    /// §1's footer draws there, and a band handed back to the grid is one the footer would
    /// overdraw rows in. Reserving it also means the geometry does not move when the child
    /// dies — no regrid, no rewrap of the buffer §1 is keeping.
    pub(super) fn chrome_wanted(&self) -> Chrome {
        let alt = self.alt_screen();
        // Reserved for a dock that *will* exist, not only for one that already does.
        // `dock_can_render` reads `edit_line`, which is `None` for the first tens of
        // milliseconds of every zsh session — so keying the reservation off it alone
        // meant the band appeared the moment the shell's first report landed, and
        // flipping it regrids and sends `SIGWINCH`. Measured: 27 rows before, 25 after,
        // and the dock visibly jumping at every startup. Whether a report is coming is
        // known at spawn, so ask that instead.
        let has_dock =
            self.dock_startup.reserves_dock() || self.session.as_ref().is_some_and(dock_can_render);
        Chrome {
            dock: (has_dock && !self.inline_agent_dock.releases_dock() && !alt)
                || self.session_dead(),
            alt,
        }
    }

    /// Where §4's chrome bands sit, in points, for pass 0 to composite.
    ///
    /// These are drawn by the substrate rather than as blended quads because the blend
    /// unit works in linear light and the handoff's alphas were authored in sRGB — see
    /// `chromeOver` in `substrate.metal`. The Rust side's job is only to say where.
    pub(super) fn chrome_bands(&self) -> crate::substrate::ChromeBands {
        let scale = self.layout.scale;
        let to_pt = |v: f64| (v / scale) as f32;
        let off = f32::MAX;

        // The status bar gives its band back to the grid on the alternate screen.
        let status_top = if self.alt_screen() {
            off
        } else {
            to_pt(self.layout.status_bar_band().0)
        };
        // The dock hairline exists only while the dock is the input surface.
        let dock_rule_y = if self.dock_geometry.is_some() {
            to_pt(self.layout.card_band().0)
        } else {
            off
        };

        crate::substrate::ChromeBands {
            titlebar_height: to_pt(self.layout.chrome_top.round()),
            dock_rule_y,
            status_top,
            // 0.5 pt, floored at one device pixel — the same rule every other hairline
            // in this window is snapped with.
            hairline: to_pt((0.5 * scale).max(1.0)),
        }
    }

    pub(super) fn dock_metrics(&self) -> crate::elements::kit::Metrics {
        // T supplies the real grid cell; U enters only through geometry scale. The body
        // face itself is therefore never zoomed with the surrounding chrome.
        crate::elements::kit::Metrics::new(
            self.layout.scale * self.layout.ui_scale,
            self.layout.cell_w,
            self.layout.cell_h,
        )
        .with_device_scale(self.layout.scale)
    }

    #[cfg(windows)]
    const WIN_TAB_OPEN_SECONDS: f64 = 0.22;
    #[cfg(windows)]
    const WIN_TAB_CLOSE_SECONDS: f64 = 0.18;
    #[cfg(windows)]
    const WIN_TAB_SWITCH_SECONDS: f64 = 0.18;
    #[cfg(windows)]
    const WIN_PLUS_HOLD_SECONDS: f64 = 0.32;
    #[cfg(windows)]
    const WIN_POPUP_OPEN_SECONDS: f64 = 0.14;

    #[cfg(windows)]
    fn win_tab_duration(&self, base: f64) -> f64 {
        if !self.motion_enabled || self.motion.scale <= 0.0 {
            return 0.0;
        }
        (base * f64::from(self.motion.scale)).clamp(0.06, 0.50)
    }

    /// Marks this renderer as a Windows-only chrome overlay renderer (titlebar, tabs,
    /// split dividers, and full-window modals) with no terminal pane content.
    #[cfg(windows)]
    pub fn set_win_chrome_only(&mut self, chrome_only: bool) {
        self.win_chrome_only = chrome_only;
        if chrome_only {
            self.pane_focused = false;
            self.focus_fade_start = None;
            self.focus_fade_from = 0.0;
        }
        self.chrome_dirty = true;
    }

    /// Updates split-pane divider lines and hover/active highlights for the Windows
    /// chrome pass.
    #[cfg(windows)]
    pub fn set_win_split_dividers(&mut self, dividers: Vec<WinSplitDivider>, now: f64) {
        if self.win_split_dividers == dividers {
            return;
        }
        self.win_split_dividers = dividers;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    #[cfg(windows)]
    fn draw_win_split_dividers(&mut self, atlas: &mut mt_atlas::Atlas) {
        if self.win_split_dividers.is_empty() {
            return;
        }
        let scale = self.layout.scale;
        let line = crate::elements::kit::rule(&self.theme, 1.0);
        let divs = self.win_split_dividers.clone();
        let theme = self.theme;
        let m = self.dock_metrics().with_device_scale(scale);
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        for div in divs {
            if div.rect[2] <= 0.0 || div.rect[3] <= 0.0 {
                continue;
            }
            kit.push_shape(crate::shape::ShapeInstance {
                origin: [div.rect[0] as f32, div.rect[1] as f32],
                size: [div.rect[2] as f32, div.rect[3] as f32],
                radius: 0.0,
                stroke_w: 0.0,
                fill: line,
                stroke_col: 0,
                birth_ms: 0,
                anim: 0,
                square_corners: 0,
            });
            if div.hovered || div.active {
                let thick = (3.0 * scale).round().max(2.0);
                let fill = Role::Accent.at(&theme, if div.active { 0.85 } else { 0.45 });
                let (origin, size) = if div.vertical {
                    let cx = div.rect[0] + div.rect[2] * 0.5;
                    (
                        [(cx - thick * 0.5) as f32, div.rect[1] as f32],
                        [thick as f32, div.rect[3] as f32],
                    )
                } else {
                    let cy = div.rect[1] + div.rect[3] * 0.5;
                    (
                        [div.rect[0] as f32, (cy - thick * 0.5) as f32],
                        [div.rect[2] as f32, thick as f32],
                    )
                };
                kit.push_shape(crate::shape::ShapeInstance {
                    origin,
                    size,
                    radius: (1.5 * scale) as f32,
                    stroke_w: 0.0,
                    fill,
                    stroke_col: 0,
                    birth_ms: 0,
                    anim: 0,
                    square_corners: 0,
                });
            }
        }
    }

    /// Updates the Windows header tab strip items and visibility.
    #[cfg(windows)]
    pub fn set_win_tabs(&mut self, tabs: Vec<WinTabItem>, visible: bool, now: f64) {
        if self.win_tabs == tabs && self.win_tabs_visible == visible {
            return;
        }
        self.win_tabs = tabs;
        self.win_tabs_visible = visible;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    /// Updates the hovered hit target inside the Windows header tab strip.
    #[cfg(windows)]
    pub fn set_win_tab_hover(&mut self, hover: Option<WinTabHit>, now: f64) {
        if self.win_tab_hover == hover {
            return;
        }
        self.win_tab_hover = hover;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    /// Starts an entrance animation for a newly opened Windows tab.
    #[cfg(windows)]
    pub fn animate_win_tab_open(&mut self, id: u64, now: f64) {
        let dur = self.win_tab_duration(Self::WIN_TAB_OPEN_SECONDS);
        if dur <= 0.0 {
            return;
        }
        self.win_tab_motion.opening.retain(|(existing, _)| *existing != id);
        self.win_tab_motion.opening.push((id, now));
        self.chrome_dirty = true;
        self.pacer.note_animation(now, dur);
        self.pacer.wake_once(now);
    }

    /// Starts a collapse animation for a closed Windows tab at `insert_idx`.
    #[cfg(windows)]
    pub fn animate_win_tab_close(
        &mut self,
        insert_idx: usize,
        title: String,
        was_active: bool,
        now: f64,
    ) {
        let dur = self.win_tab_duration(Self::WIN_TAB_CLOSE_SECONDS);
        if dur <= 0.0 {
            return;
        }
        self.win_tab_motion.closing.push(WinClosingTab {
            insert_idx,
            title,
            was_active,
            start: now,
        });
        self.chrome_dirty = true;
        self.pacer.note_animation(now, dur);
        self.pacer.wake_once(now);
    }

    /// Starts an active-indicator glide from `from_tab_rect` to the new active tab.
    #[cfg(windows)]
    pub fn animate_win_tab_switch(&mut self, from_tab_rect: Option<[f64; 4]>, now: f64) {
        let Some([x, _, w, _]) = from_tab_rect else {
            return;
        };
        let dur = self.win_tab_duration(Self::WIN_TAB_SWITCH_SECONDS);
        if dur <= 0.0 {
            return;
        }
        self.win_tab_motion.indicator_from = Some((x, w, now));
        self.chrome_dirty = true;
        self.pacer.note_animation(now, dur);
        self.pacer.wake_once(now);
    }

    /// Updates the long-press hold timestamp on the `+` button for visual feedback.
    #[cfg(windows)]
    pub fn set_win_plus_press(&mut self, started: Option<f64>, now: f64) {
        if self.win_tab_motion.plus_press_start == started {
            return;
        }
        self.win_tab_motion.plus_press_start = started;
        self.chrome_dirty = true;
        if started.is_some() {
            self.pacer.note_animation(now, Self::WIN_PLUS_HOLD_SECONDS);
        }
        self.pacer.wake_once(now);
    }

    /// Advances active tab strip animations once per frame and drops finished entries.
    #[cfg(windows)]
    pub(super) fn advance_win_tab_animations(&mut self, now: f64) {
        let popup_animating = self.win_popup.as_ref().is_some_and(|p| p.animating);
        let confirm_animating = self.win_confirm.as_ref().is_some_and(|c| c.animating);
        let switcher_animating = self.win_switcher.as_ref().is_some_and(|s| s.animating);
        let rename_animating = self.win_rename.as_ref().is_some_and(|r| r.animating);
        let had_active = !self.win_tab_motion.opening.is_empty()
            || !self.win_tab_motion.closing.is_empty()
            || self.win_tab_motion.indicator_from.is_some()
            || self.win_tab_motion.plus_press_start.is_some()
            || popup_animating
            || confirm_animating
            || switcher_animating
            || rename_animating;
        if !had_active {
            return;
        }
        let open_dur = self.win_tab_duration(Self::WIN_TAB_OPEN_SECONDS);
        let close_dur = self.win_tab_duration(Self::WIN_TAB_CLOSE_SECONDS);
        let switch_dur = self.win_tab_duration(Self::WIN_TAB_SWITCH_SECONDS);
        let popup_dur = self.win_tab_duration(Self::WIN_POPUP_OPEN_SECONDS);

        self.win_tab_motion
            .opening
            .retain(|(_, start)| open_dur > 0.0 && now - *start < open_dur);
        self.win_tab_motion
            .closing
            .retain(|c| close_dur > 0.0 && now - c.start < close_dur);
        if let Some((_, _, start)) = self.win_tab_motion.indicator_from
            && (switch_dur <= 0.0 || now - start >= switch_dur)
        {
            self.win_tab_motion.indicator_from = None;
        }
        if let Some(popup) = &mut self.win_popup
            && popup.animating
            && (popup_dur <= 0.0 || now - popup.opened_at >= popup_dur)
        {
            popup.animating = false;
        }
        if let Some(confirm) = &mut self.win_confirm
            && confirm.animating
            && (popup_dur <= 0.0 || now - confirm.opened_at >= popup_dur)
        {
            confirm.animating = false;
        }
        if let Some(switcher) = &mut self.win_switcher
            && switcher.animating
            && (popup_dur <= 0.0 || now - switcher.opened_at >= popup_dur)
        {
            switcher.animating = false;
        }
        if let Some(rename) = &mut self.win_rename
            && rename.animating
            && (popup_dur <= 0.0 || now - rename.opened_at >= popup_dur)
        {
            rename.animating = false;
        }
        self.chrome_dirty = true;
    }

    /// Opens a GPU-rendered Metalterm popover menu anchored at device-pixel `anchor`.
    #[cfg(windows)]
    pub fn open_win_popup(
        &mut self,
        anchor: [f64; 2],
        title: Option<String>,
        items: Vec<WinPopupItem>,
        now: f64,
    ) {
        if items.is_empty() {
            self.close_win_popup(now);
            return;
        }
        let s = self.layout.scale * self.layout.ui_scale;
        let m = self.dock_metrics();
        let width = {
            let atlas = Rc::clone(&self.atlas_handle.atlas);
            let mut atlas = atlas.borrow_mut();
            let mut scratch = crate::elements::kit::DrawList::default();
            let mut kit = Kit::new(&mut atlas, &mut self.ui_faces, &mut scratch, &self.theme, m);
            let mut max_content = 0.0f64;
            if let Some(t) = &title {
                let tw = kit.text_width(
                    t,
                    crate::overlay::controls::EYEBROW_PT,
                    crate::overlay::controls::WEIGHT_MEDIUM,
                ) + t.chars().count() as f64
                    * crate::overlay::controls::EYEBROW_TRACKING_EM
                    * crate::overlay::controls::EYEBROW_PT
                    * m.zoom
                    * m.scale;
                max_content = max_content.max(tw);
            }
            for item in &items {
                let mut row_w = kit.text_width(
                    &item.label,
                    crate::overlay::controls::LABEL_PT,
                    crate::overlay::controls::WEIGHT_MEDIUM,
                );
                if item.accent_dot {
                    row_w += 12.0 * s;
                }
                if let Some(sc) = &item.shortcut {
                    row_w += 22.0 * s
                        + kit.text_width(sc, 9.5, crate::overlay::controls::WEIGHT_REGULAR);
                }
                max_content = max_content.max(row_w);
            }
            let min_w = 188.0 * s;
            let max_w = (self.layout.viewport[0] - 16.0 * s).clamp(min_w, 320.0 * s);
            (max_content + 34.0 * s).clamp(min_w, max_w)
        };

        let dur = self.win_tab_duration(Self::WIN_POPUP_OPEN_SECONDS);
        self.win_popup = Some(WinPopupMenu {
            title,
            anchor,
            items,
            selected: None,
            width,
            opened_at: now,
            animating: dur > 0.0,
        });
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
        if dur > 0.0 {
            self.pacer.note_animation(now, dur);
        }
    }

    /// Closes the Windows popover menu if open.
    #[cfg(windows)]
    pub fn close_win_popup(&mut self, now: f64) {
        if self.win_popup.take().is_some() {
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
    }

    /// Whether a Windows GPU popover menu is currently open.
    #[cfg(windows)]
    #[must_use]
    pub fn win_popup_open(&self) -> bool {
        self.win_popup.is_some()
    }

    /// Updates popup hover highlight for device-pixel `point`.
    /// Returns `true` when the pointer rests over an enabled item.
    #[cfg(windows)]
    pub fn win_popup_pointer_move(&mut self, point: [f64; 2], now: f64) -> bool {
        let hit = self.win_popup_hit_index(point);
        let Some(popup) = &mut self.win_popup else {
            return false;
        };
        if popup.selected != hit {
            popup.selected = hit;
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
        hit.is_some()
    }

    /// Returns the enabled item ID at device-pixel `point` without changing popup state.
    #[cfg(windows)]
    #[must_use]
    pub fn win_popup_hit_item(&self, point: [f64; 2]) -> Option<u32> {
        let idx = self.win_popup_hit_index(point)?;
        self.win_popup
            .as_ref()?
            .items
            .get(idx)
            .filter(|item| item.enabled)
            .map(|item| item.id)
    }

    /// Handles a left click inside or outside the open popover.
    ///
    /// Returns `None` when clicked outside (closing the menu), `Some(Some(id))` when
    /// an enabled item is activated (closing the menu), or `Some(None)` when clicking
    /// inert padding/headers inside the menu.
    #[cfg(windows)]
    pub fn win_popup_click(&mut self, point: [f64; 2], now: f64) -> Option<Option<u32>> {
        let layout = self.win_popup_layout()?;
        if !win_rect_contains(layout.panel, point) {
            self.close_win_popup(now);
            return None;
        }
        for (idx, rect) in layout.rows {
            if win_rect_contains(rect, point) {
                if let Some(item) = self.win_popup.as_ref().and_then(|p| p.items.get(idx))
                    && item.enabled
                {
                    let id = item.id;
                    self.close_win_popup(now);
                    return Some(Some(id));
                }
                return Some(None);
            }
        }
        Some(None)
    }

    /// Handles Win32 virtual keys while the popover is open.
    ///
    /// Returns `None` if no popup is open, `Some(Some(id))` when an item is activated
    /// (`Enter`/`Space`), or `Some(None)` when consumed (navigation or `Escape`).
    #[cfg(windows)]
    pub fn win_popup_key(&mut self, vk: u16, now: f64) -> Option<Option<u32>> {
        const VK_RETURN: u16 = 0x0D;
        const VK_ESCAPE: u16 = 0x1B;
        const VK_SPACE: u16 = 0x20;
        const VK_END: u16 = 0x23;
        const VK_HOME: u16 = 0x24;
        const VK_UP: u16 = 0x26;
        const VK_DOWN: u16 = 0x28;

        let popup = self.win_popup.as_mut()?;
        match vk {
            VK_ESCAPE => {
                self.close_win_popup(now);
                Some(None)
            }
            VK_RETURN | VK_SPACE => {
                if let Some(idx) = popup.selected
                    && let Some(item) = popup.items.get(idx)
                    && item.enabled
                {
                    let id = item.id;
                    self.close_win_popup(now);
                    Some(Some(id))
                } else {
                    Some(None)
                }
            }
            VK_DOWN => {
                let next = next_enabled_popup_index(&popup.items, popup.selected, 1);
                if popup.selected != next {
                    popup.selected = next;
                    self.chrome_dirty = true;
                    self.pacer.wake_once(now);
                }
                Some(None)
            }
            VK_UP => {
                let next = next_enabled_popup_index(&popup.items, popup.selected, -1);
                if popup.selected != next {
                    popup.selected = next;
                    self.chrome_dirty = true;
                    self.pacer.wake_once(now);
                }
                Some(None)
            }
            VK_HOME => {
                let next = popup.items.iter().position(|i| i.enabled);
                if popup.selected != next {
                    popup.selected = next;
                    self.chrome_dirty = true;
                    self.pacer.wake_once(now);
                }
                Some(None)
            }
            VK_END => {
                let next = popup.items.iter().rposition(|i| i.enabled);
                if popup.selected != next {
                    popup.selected = next;
                    self.chrome_dirty = true;
                    self.pacer.wake_once(now);
                }
                Some(None)
            }
            _ => Some(None),
        }
    }

    #[cfg(windows)]
    fn win_popup_hit_index(&self, point: [f64; 2]) -> Option<usize> {
        let layout = self.win_popup_layout()?;
        let items = &self.win_popup.as_ref()?.items;
        layout.rows.into_iter().find_map(|(idx, rect)| {
            (win_rect_contains(rect, point) && items.get(idx).is_some_and(|item| item.enabled))
                .then_some(idx)
        })
    }

    #[cfg(windows)]
    fn win_popup_layout(&self) -> Option<WinPopupLayout> {
        let popup = self.win_popup.as_ref()?;
        let s = self.layout.scale * self.layout.ui_scale;
        let pad_x = 5.0 * s;
        let pad_y = 6.0 * s;
        let eyebrow_h = 22.0 * s;
        let row_h = 28.0 * s;
        let sep_h = 9.0 * s;
        let margin = 8.0 * s;

        let mut content_h = pad_y * 2.0;
        if popup.title.is_some() {
            content_h += eyebrow_h;
        }
        for (idx, item) in popup.items.iter().enumerate() {
            if idx > 0 && item.separator_before {
                content_h += sep_h;
            }
            content_h += row_h;
        }

        let vw = self.layout.viewport[0];
        let vh = self.layout.viewport[1];
        let w = popup.width.min((vw - 2.0 * margin).max(80.0 * s));
        let h = content_h;

        let x = if popup.anchor[0] + w <= vw - margin {
            popup.anchor[0].max(margin)
        } else if popup.anchor[0] - w >= margin {
            popup.anchor[0] - w
        } else {
            (vw - margin - w).max(margin)
        };
        let y = if popup.anchor[1] + h <= vh - margin {
            popup.anchor[1].max(margin)
        } else {
            (popup.anchor[1] - h).clamp(margin, (vh - margin - h).max(margin))
        };

        let panel = crate::elements::kit::Rect { x, y, w, h };
        let mut cur_y = y + pad_y;
        let eyebrow_y = popup.title.as_ref().map(|_| {
            let ey = cur_y;
            cur_y += eyebrow_h;
            ey
        });

        let mut separators = Vec::new();
        let mut rows = Vec::with_capacity(popup.items.len());
        let row_w = (w - 2.0 * pad_x).max(0.0);
        for (idx, item) in popup.items.iter().enumerate() {
            if idx > 0 && item.separator_before {
                separators.push(cur_y + sep_h * 0.5);
                cur_y += sep_h;
            }
            rows.push((
                idx,
                crate::elements::kit::Rect {
                    x: x + pad_x,
                    y: cur_y,
                    w: row_w,
                    h: row_h,
                },
            ));
            cur_y += row_h;
        }

        Some(WinPopupLayout {
            panel,
            eyebrow_y,
            separators,
            rows,
        })
    }

    #[cfg(windows)]
    fn draw_win_popup(&mut self, atlas: &mut mt_atlas::Atlas, now: f64) {
        let Some(popup) = self.win_popup.clone() else {
            return;
        };
        let Some(layout) = self.win_popup_layout() else {
            return;
        };
        let s = self.layout.scale * self.layout.ui_scale;
        let m = self.dock_metrics();
        let dur = self.win_tab_duration(Self::WIN_POPUP_OPEN_SECONDS);
        let t = if popup.animating && dur > 0.0 {
            ((now - popup.opened_at) / dur).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let ease = 1.0 - (1.0 - t).powi(3);
        let alpha = ease;
        let y_shift = -(1.0 - ease) * 5.0 * s;

        let panel_rect = crate::elements::kit::Rect {
            x: layout.panel.x,
            y: layout.panel.y + y_shift,
            w: layout.panel.w,
            h: layout.panel.h,
        };
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        crate::overlay::controls::panel(&mut kit, panel_rect, 10.0, alpha, s, false);

        if let (Some(title), Some(ey)) = (&popup.title, layout.eyebrow_y) {
            let (eb_base, _) = kit.text_metrics(
                crate::overlay::controls::EYEBROW_PT,
                crate::overlay::controls::WEIGHT_MEDIUM,
            );
            crate::overlay::controls::eyebrow(
                &mut kit,
                title,
                panel_rect.x + 15.0 * s,
                ey + y_shift + 4.0 * s + eb_base,
                alpha,
            );
        }

        for sep_y in layout.separators {
            crate::overlay::controls::rule(
                &mut kit,
                panel_rect.x + 10.0 * s,
                sep_y + y_shift,
                (panel_rect.w - 20.0 * s).max(1.0),
                alpha as f32,
            );
        }

        let theme = *kit.theme();
        let mut reg_metrics: Option<(f64, f64)> = None;
        let mut med_metrics: Option<(f64, f64)> = None;

        for (idx, row) in layout.rows {
            let Some(item) = popup.items.get(idx) else {
                continue;
            };
            let selected = popup.selected == Some(idx) && item.enabled;
            let row_rect = crate::elements::kit::Rect {
                x: row.x,
                y: row.y + y_shift,
                w: row.w,
                h: row.h,
            };
            if selected {
                kit.panel(
                    row_rect,
                    6.0 * s,
                    crate::elements::kit::with_alpha(theme.selection_a(), alpha as f32),
                    Role::Accent.at(&theme, 0.22 * alpha as f32),
                    m.hairline,
                );
            }

            let weight = if selected {
                crate::overlay::controls::WEIGHT_MEDIUM
            } else {
                crate::overlay::controls::WEIGHT_REGULAR
            };
            let (baseline, line_h) = if selected {
                *med_metrics.get_or_insert_with(|| {
                    kit.text_metrics(crate::overlay::controls::LABEL_PT, weight)
                })
            } else {
                *reg_metrics.get_or_insert_with(|| {
                    kit.text_metrics(crate::overlay::controls::LABEL_PT, weight)
                })
            };
            let pen_y = row_rect.y + (row_rect.h - line_h) * 0.5 + baseline;
            let mut tx = row_rect.x + 10.0 * s;

            if item.accent_dot {
                let dot_s = (5.0 * s).max(5.0);
                let dot_alpha = if !item.enabled {
                    0.35
                } else if selected {
                    0.98
                } else {
                    0.72
                };
                let dot_fill = item.dot_color.map_or_else(
                    || Role::Accent.at(&theme, (dot_alpha * alpha) as f32),
                    |c| crate::elements::kit::with_alpha(c, (dot_alpha * alpha) as f32),
                );
                kit.panel(
                    crate::elements::kit::Rect {
                        x: tx,
                        y: row_rect.y + (row_rect.h - dot_s) * 0.5,
                        w: dot_s,
                        h: dot_s,
                    },
                    dot_s * 0.5,
                    dot_fill,
                    0,
                    0.0,
                );
                tx += dot_s + 7.0 * s;
            }

            let mut right_bound = row_rect.right() - 10.0 * s;
            if let Some(sc) = &item.shortcut {
                let sc_w = kit.text_width(sc, 9.5, crate::overlay::controls::WEIGHT_REGULAR);
                let sc_x = row_rect.right() - 10.0 * s - sc_w;
                let (sc_base, sc_h) =
                    kit.text_metrics(9.5, crate::overlay::controls::WEIGHT_REGULAR);
                let sc_y = row_rect.y + (row_rect.h - sc_h) * 0.5 + sc_base;
                let sc_color = if selected {
                    crate::elements::kit::with_alpha(
                        Role::Fg.color(&theme),
                        (0.72 * alpha) as f32,
                    )
                } else if item.enabled {
                    crate::overlay::controls::text_tier(
                        &kit,
                        Role::Dim,
                        crate::overlay::controls::tier::METADATA,
                        alpha,
                    )
                } else {
                    crate::overlay::controls::text_tier(
                        &kit,
                        Role::Dim,
                        crate::overlay::controls::tier::FAINT,
                        alpha,
                    )
                };
                kit.text(
                    sc,
                    [sc_x, sc_y],
                    9.5,
                    crate::overlay::controls::WEIGHT_REGULAR,
                    sc_color,
                );
                right_bound = sc_x - 10.0 * s;
            }

            let max_label_w = (right_bound - tx).max(0.0);
            if max_label_w > 6.0 * s && !item.label.is_empty() {
                let label = fit_tab_title(
                    &mut kit,
                    &item.label,
                    max_label_w,
                    crate::overlay::controls::LABEL_PT,
                    weight,
                );
                if !label.is_empty() {
                    let fg = if !item.enabled {
                        crate::overlay::controls::text_tier(
                            &kit,
                            Role::Dim,
                            crate::overlay::controls::tier::FAINT,
                            alpha,
                        )
                    } else if selected {
                        crate::overlay::controls::ink(&kit, Role::Fg, 1.0, alpha)
                    } else {
                        crate::overlay::controls::text_tier(
                            &kit,
                            Role::Fg,
                            crate::overlay::controls::tier::STRONG,
                            alpha,
                        )
                    };
                    kit.text(
                        &label,
                        [tx, pen_y],
                        crate::overlay::controls::LABEL_PT,
                        weight,
                        fg,
                    );
                }
            }
        }
    }

    /// Closes any active Windows modal overlay (`popup`, `confirm`, `switcher`, `rename`).
    #[cfg(windows)]
    fn close_win_submodals(&mut self) {
        self.win_popup = None;
        self.win_confirm = None;
        self.win_switcher = None;
        self.win_rename = None;
    }

    #[cfg(windows)]
    fn modal_entrance(&self, opened_at: f64, animating: bool, now: f64) -> (f64, f64) {
        let dur = self.win_tab_duration(Self::WIN_POPUP_OPEN_SECONDS);
        let t = if dur > 0.0 && animating {
            ((now - opened_at) / dur).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let alpha = 1.0 - (1.0 - t).powi(3);
        let s = self.layout.scale * self.layout.ui_scale;
        (alpha, (1.0 - alpha) * -8.0 * s)
    }

    /// Opens the GPU close-confirmation dialog centered in the window.
    #[cfg(windows)]
    pub fn open_win_confirm(
        &mut self,
        title: String,
        detail: String,
        confirm_label: String,
        now: f64,
    ) {
        self.close_win_submodals();
        let dur = self.win_tab_duration(Self::WIN_POPUP_OPEN_SECONDS);
        self.win_confirm = Some(WinConfirmDialog {
            title,
            detail,
            confirm_label,
            opened_at: now,
            animating: dur > 0.0,
            focused_confirm: true,
            hovered: None,
        });
        self.chrome_dirty = true;
        if dur > 0.0 {
            self.pacer.note_animation(now, dur);
        }
        self.pacer.wake_once(now);
    }

    /// Closes any active GPU close-confirmation dialog.
    #[cfg(windows)]
    pub fn close_win_confirm(&mut self, now: f64) {
        if self.win_confirm.take().is_some() {
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
    }

    /// Whether the Windows close-confirmation dialog is currently visible.
    #[cfg(windows)]
    #[must_use]
    pub fn win_confirm_open(&self) -> bool {
        self.win_confirm.is_some()
    }

    #[cfg(windows)]
    fn win_confirm_layout_with(
        &mut self,
        atlas: &mut mt_atlas::Atlas,
        dialog: &WinConfirmDialog,
    ) -> WinConfirmLayout {
        let s = self.layout.scale * self.layout.ui_scale;
        let vw = self.layout.viewport[0];
        let vh = self.layout.viewport[1];
        let panel_w = (388.0 * s).min((vw - 24.0 * s).max(220.0));
        let pad_x = 20.0 * s;
        let pad_top = 18.0 * s;
        let pad_bottom = 16.0 * s;
        let m = self.dock_metrics();
        let mut scratch = crate::elements::kit::DrawList::default();
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut scratch, &self.theme, m);

        let title_pt = 13.5;
        let body_pt = crate::overlay::controls::LABEL_PT;
        let btn_pt = 11.5;
        let (_, title_h) = kit.text_metrics(title_pt, crate::overlay::controls::WEIGHT_MEDIUM);
        let (_, body_h) = kit.text_metrics(body_pt, crate::elements::kit::WEIGHT_REGULAR);
        let lines = wrap_dialog_lines(
            &mut kit,
            &dialog.detail,
            (panel_w - 2.0 * pad_x).max(60.0),
            body_pt,
            crate::elements::kit::WEIGHT_REGULAR,
        );
        let line_gap = 3.0 * s;
        let detail_h = if lines.is_empty() {
            0.0
        } else {
            lines.len() as f64 * body_h + (lines.len() - 1) as f64 * line_gap
        };
        let btn_h = 28.0 * s;
        let btn_pad_x = 14.0 * s;
        let cancel_w = (kit.text_width("Cancel", btn_pt, crate::overlay::controls::WEIGHT_MEDIUM)
            + 2.0 * btn_pad_x)
            .max(76.0 * s);
        let confirm_w = (kit.text_width(
            &dialog.confirm_label,
            btn_pt,
            crate::overlay::controls::WEIGHT_MEDIUM,
        ) + 2.0 * btn_pad_x)
            .max(92.0 * s);
        let panel_h = pad_top + title_h + 8.0 * s + detail_h + 18.0 * s + btn_h + pad_bottom;
        let panel_x = ((vw - panel_w) * 0.5).max(8.0);
        let panel_y = ((vh - panel_h) * 0.45).max(8.0);
        let panel = crate::elements::kit::Rect {
            x: panel_x,
            y: panel_y,
            w: panel_w,
            h: panel_h,
        };
        let btn_y = panel.bottom() - pad_bottom - btn_h;
        let btn_gap = 8.0 * s;
        let confirm = crate::elements::kit::Rect {
            x: panel.right() - pad_x - confirm_w,
            y: btn_y,
            w: confirm_w,
            h: btn_h,
        };
        let cancel = crate::elements::kit::Rect {
            x: confirm.x - btn_gap - cancel_w,
            y: btn_y,
            w: cancel_w,
            h: btn_h,
        };
        WinConfirmLayout {
            panel,
            detail_lines: lines,
            cancel,
            confirm,
        }
    }

    #[cfg(windows)]
    fn win_confirm_hit(&mut self, point: [f64; 2]) -> Option<WinConfirmHit> {
        let dialog = self.win_confirm.as_ref()?.clone();
        let atlas_rc = Rc::clone(&self.atlas_handle.atlas);
        let layout = {
            let mut atlas = atlas_rc.borrow_mut();
            self.win_confirm_layout_with(&mut atlas, &dialog)
        };
        if win_rect_contains(layout.confirm, point) {
            Some(WinConfirmHit::Confirm)
        } else if win_rect_contains(layout.cancel, point) {
            Some(WinConfirmHit::Cancel)
        } else if win_rect_contains(layout.panel, point) {
            Some(WinConfirmHit::Panel)
        } else {
            Some(WinConfirmHit::Outside)
        }
    }

    /// Updates button hover in the close-confirmation dialog. Returns true if over a button.
    #[cfg(windows)]
    pub fn win_confirm_pointer_move(&mut self, point: [f64; 2], now: f64) -> bool {
        let next = match self.win_confirm_hit(point) {
            Some(WinConfirmHit::Confirm) => Some(WinConfirmResult::Confirm),
            Some(WinConfirmHit::Cancel) => Some(WinConfirmResult::Cancel),
            _ => None,
        };
        if let Some(dialog) = &mut self.win_confirm
            && dialog.hovered != next
        {
            dialog.hovered = next;
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
        next.is_some()
    }

    /// Handles a left click while the close-confirmation dialog is open.
    #[cfg(windows)]
    pub fn win_confirm_click(&mut self, point: [f64; 2], now: f64) -> Option<WinConfirmResult> {
        let hit = self.win_confirm_hit(point)?;
        match hit {
            WinConfirmHit::Confirm => {
                self.win_confirm = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                Some(WinConfirmResult::Confirm)
            }
            WinConfirmHit::Cancel | WinConfirmHit::Outside => {
                self.win_confirm = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                Some(WinConfirmResult::Cancel)
            }
            WinConfirmHit::Panel => None,
        }
    }

    /// Handles keyboard input while the close-confirmation dialog is open.
    #[cfg(windows)]
    pub fn win_confirm_key(&mut self, vk: u16, now: f64) -> Option<WinConfirmResult> {
        const VK_TAB: u16 = 0x09;
        const VK_RETURN: u16 = 0x0D;
        const VK_ESCAPE: u16 = 0x1B;
        const VK_LEFT: u16 = 0x25;
        const VK_RIGHT: u16 = 0x27;

        let dialog = self.win_confirm.as_mut()?;
        match vk {
            VK_ESCAPE => {
                self.win_confirm = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                Some(WinConfirmResult::Cancel)
            }
            VK_RETURN => {
                let result = if dialog.focused_confirm {
                    WinConfirmResult::Confirm
                } else {
                    WinConfirmResult::Cancel
                };
                self.win_confirm = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                Some(result)
            }
            VK_TAB | VK_LEFT | VK_RIGHT => {
                dialog.focused_confirm = !dialog.focused_confirm;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                None
            }
            _ => None,
        }
    }

    #[cfg(windows)]
    fn draw_win_confirm(&mut self, atlas: &mut mt_atlas::Atlas, now: f64) {
        let Some(dialog) = self.win_confirm.clone() else {
            return;
        };
        let (alpha, y_shift) = self.modal_entrance(dialog.opened_at, dialog.animating, now);
        let s = self.layout.scale * self.layout.ui_scale;
        let layout = self.win_confirm_layout_with(atlas, &dialog);
        let m = self.dock_metrics();
        let vw = self.layout.viewport[0];
        let vh = self.layout.viewport[1];
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);

        draw_win_scrim(&mut kit, vw, vh, alpha);

        let panel_rect = crate::elements::kit::Rect {
            x: layout.panel.x,
            y: layout.panel.y + y_shift,
            w: layout.panel.w,
            h: layout.panel.h,
        };
        crate::overlay::controls::panel(&mut kit, panel_rect, 12.0, alpha, s, false);

        let pad_x = 20.0 * s;
        let pad_top = 18.0 * s;
        let title_pt = 13.5;
        let body_pt = crate::overlay::controls::LABEL_PT;
        let btn_pt = 11.5;

        let (t_base, t_h) = kit.text_metrics(title_pt, crate::overlay::controls::WEIGHT_MEDIUM);
        let title_col = crate::overlay::controls::ink(&kit, Role::Fg, 1.0, alpha);
        kit.text(
            &dialog.title,
            [panel_rect.x + pad_x, panel_rect.y + pad_top + t_base],
            title_pt,
            crate::overlay::controls::WEIGHT_MEDIUM,
            title_col,
        );

        let (b_base, b_h) = kit.text_metrics(body_pt, crate::elements::kit::WEIGHT_REGULAR);
        let body_col = crate::overlay::controls::text_tier(
            &kit,
            Role::Dim,
            crate::overlay::controls::tier::METADATA,
            alpha,
        );
        let mut cur_y = panel_rect.y + pad_top + t_h + 8.0 * s;
        let line_gap = 3.0 * s;
        for line in &layout.detail_lines {
            kit.text(
                line,
                [panel_rect.x + pad_x, cur_y + b_base],
                body_pt,
                crate::elements::kit::WEIGHT_REGULAR,
                body_col,
            );
            cur_y += b_h + line_gap;
        }

        // Cancel button
        let cancel_rect = crate::elements::kit::Rect {
            x: layout.cancel.x,
            y: layout.cancel.y + y_shift,
            w: layout.cancel.w,
            h: layout.cancel.h,
        };
        draw_win_modal_button(
            &mut kit,
            cancel_rect,
            "Cancel",
            btn_pt,
            alpha,
            s,
            m.hairline,
            dialog.hovered == Some(WinConfirmResult::Cancel),
            !dialog.focused_confirm,
            false,
        );

        // Destructive Confirm button
        let confirm_rect = crate::elements::kit::Rect {
            x: layout.confirm.x,
            y: layout.confirm.y + y_shift,
            w: layout.confirm.w,
            h: layout.confirm.h,
        };
        draw_win_modal_button(
            &mut kit,
            confirm_rect,
            &dialog.confirm_label,
            btn_pt,
            alpha,
            s,
            m.hairline,
            dialog.hovered == Some(WinConfirmResult::Confirm),
            dialog.focused_confirm,
            true,
        );
    }

    // ---- GPU Tab Switcher (`ShowAllTabs`) ------------------------------------

    #[cfg(windows)]
    pub fn open_win_switcher(&mut self, active_idx: usize, now: f64) {
        self.close_win_submodals();
        let dur = self.win_tab_duration(Self::WIN_POPUP_OPEN_SECONDS);
        let selected = active_idx.min(self.win_tabs.len().saturating_sub(1));
        self.win_switcher = Some(WinTabSwitcher {
            filter: String::new(),
            selected,
            opened_at: now,
            animating: dur > 0.0,
            hovered: None,
        });
        self.chrome_dirty = true;
        if dur > 0.0 {
            self.pacer.note_animation(now, dur);
        }
        self.pacer.wake_once(now);
    }

    #[cfg(windows)]
    pub fn close_win_switcher(&mut self, now: f64) {
        if self.win_switcher.take().is_some() {
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
    }

    #[cfg(windows)]
    #[must_use]
    pub fn win_switcher_open(&self) -> bool {
        self.win_switcher.is_some()
    }

    #[cfg(windows)]
    fn win_switcher_matches(&self, filter: &str) -> Vec<usize> {
        let q = filter.trim().to_ascii_lowercase();
        self.win_tabs
            .iter()
            .enumerate()
            .filter(|(_, item)| q.is_empty() || item.title.to_ascii_lowercase().contains(&q))
            .map(|(idx, _)| idx)
            .collect()
    }

    #[cfg(windows)]
    fn win_switcher_layout(&self, filter: &str) -> WinSwitcherLayout {
        let s = self.layout.scale * self.layout.ui_scale;
        let vw = self.layout.viewport[0];
        let vh = self.layout.viewport[1];
        let matches = self.win_switcher_matches(filter);
        let visible_count = matches.len().clamp(1, 9);
        let panel_w = (430.0 * s).min((vw - 24.0 * s).max(240.0));
        let pad_x = 16.0 * s;
        let top_pad = 14.0 * s;
        let eyebrow_h = 16.0 * s;
        let search_h = 30.0 * s;
        let row_h = 30.0 * s;
        let row_gap = 2.0 * s;
        let bottom_pad = 14.0 * s;
        let rows_h = visible_count as f64 * row_h + visible_count.saturating_sub(1) as f64 * row_gap;
        let panel_h = top_pad + eyebrow_h + 6.0 * s + search_h + 10.0 * s + rows_h + bottom_pad;
        let panel_x = ((vw - panel_w) * 0.5).max(8.0);
        let panel_y = ((vh - panel_h) * 0.28).max(self.layout.chrome_top + 12.0 * s);
        let panel = crate::elements::kit::Rect {
            x: panel_x,
            y: panel_y,
            w: panel_w,
            h: panel_h,
        };
        let search = crate::elements::kit::Rect {
            x: panel.x + pad_x,
            y: panel.y + top_pad + eyebrow_h + 6.0 * s,
            w: panel.w - 2.0 * pad_x,
            h: search_h,
        };
        let mut rows = Vec::with_capacity(matches.len().min(9));
        let mut ry = search.bottom() + 10.0 * s;
        for tab_idx in matches.into_iter().take(9) {
            rows.push((
                tab_idx,
                crate::elements::kit::Rect {
                    x: panel.x + pad_x * 0.5,
                    y: ry,
                    w: panel.w - pad_x,
                    h: row_h,
                },
            ));
            ry += row_h + row_gap;
        }
        WinSwitcherLayout {
            panel,
            eyebrow_y: panel.y + top_pad,
            search,
            rows,
        }
    }

    #[cfg(windows)]
    pub fn win_switcher_pointer_move(&mut self, point: [f64; 2], now: f64) -> bool {
        let Some(sw) = &self.win_switcher else {
            return false;
        };
        let layout = self.win_switcher_layout(&sw.filter);
        let next = layout
            .rows
            .iter()
            .position(|(_, r)| win_rect_contains(*r, point));
        if let Some(sw) = &mut self.win_switcher
            && sw.hovered != next
        {
            sw.hovered = next;
            if let Some(pos) = next {
                sw.selected = pos;
            }
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
        next.is_some()
    }

    #[cfg(windows)]
    pub fn win_switcher_click(&mut self, point: [f64; 2], now: f64) -> Option<WinSwitcherResult> {
        let sw = self.win_switcher.as_ref()?.clone();
        let layout = self.win_switcher_layout(&sw.filter);
        for &(tab_idx, r) in &layout.rows {
            if win_rect_contains(r, point) {
                self.win_switcher = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                return Some(WinSwitcherResult::Select(tab_idx));
            }
        }
        if !win_rect_contains(layout.panel, point) {
            self.win_switcher = None;
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
            return Some(WinSwitcherResult::Cancel);
        }
        None
    }

    #[cfg(windows)]
    pub fn win_switcher_key(&mut self, vk: u16, now: f64) -> Option<WinSwitcherResult> {
        const VK_BACK: u16 = 0x08;
        const VK_TAB: u16 = 0x09;
        const VK_RETURN: u16 = 0x0D;
        const VK_ESCAPE: u16 = 0x1B;
        const VK_UP: u16 = 0x26;
        const VK_DOWN: u16 = 0x28;

        let filter = self.win_switcher.as_ref()?.filter.clone();
        let matches = self.win_switcher_matches(&filter);
        let count = matches.len().min(9);

        let sw = self.win_switcher.as_mut()?;
        match vk {
            VK_ESCAPE => {
                self.win_switcher = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                Some(WinSwitcherResult::Cancel)
            }
            VK_RETURN => {
                let target = matches.get(sw.selected).copied();
                self.win_switcher = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                Some(target.map_or(WinSwitcherResult::Cancel, WinSwitcherResult::Select))
            }
            VK_UP | VK_DOWN | VK_TAB => {
                if count > 0 {
                    let dir: isize = if vk == VK_UP { -1 } else { 1 };
                    sw.selected = ((sw.selected.min(count - 1) as isize + dir)
                        .rem_euclid(count as isize)) as usize;
                    sw.hovered = None;
                    self.chrome_dirty = true;
                    self.pacer.wake_once(now);
                }
                None
            }
            VK_BACK => {
                if sw.filter.pop().is_some() {
                    sw.selected = 0;
                    sw.hovered = None;
                    self.chrome_dirty = true;
                    self.pacer.wake_once(now);
                }
                None
            }
            0x31..=0x39 if sw.filter.is_empty() => {
                let want = (vk - 0x31) as usize;
                if let Some(&tab_idx) = matches.get(want) {
                    self.win_switcher = None;
                    self.chrome_dirty = true;
                    self.pacer.wake_once(now);
                    Some(WinSwitcherResult::Select(tab_idx))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    #[cfg(windows)]
    pub fn win_switcher_char(&mut self, ch: char, now: f64) {
        if ch.is_control() {
            return;
        }
        let Some(sw) = &mut self.win_switcher else {
            return;
        };
        if sw.filter.chars().count() < 48 {
            sw.filter.push(ch);
            sw.selected = 0;
            sw.hovered = None;
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
    }

    #[cfg(windows)]
    fn draw_win_switcher(&mut self, atlas: &mut mt_atlas::Atlas, now: f64) {
        let Some(sw) = self.win_switcher.clone() else {
            return;
        };
        let (alpha, y_shift) = self.modal_entrance(sw.opened_at, sw.animating, now);
        let s = self.layout.scale * self.layout.ui_scale;
        let layout = self.win_switcher_layout(&sw.filter);
        let m = self.dock_metrics();
        let vw = self.layout.viewport[0];
        let vh = self.layout.viewport[1];
        let tabs = self.win_tabs.clone();
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);

        draw_win_scrim(&mut kit, vw, vh, alpha);
        let panel_rect = crate::elements::kit::Rect {
            x: layout.panel.x,
            y: layout.panel.y + y_shift,
            w: layout.panel.w,
            h: layout.panel.h,
        };
        crate::overlay::controls::panel(&mut kit, panel_rect, 12.0, alpha, s, false);

        let (eb_base, _) = kit.text_metrics(
            crate::overlay::controls::EYEBROW_PT,
            crate::overlay::controls::WEIGHT_MEDIUM,
        );
        crate::overlay::controls::eyebrow(
            &mut kit,
            "OPEN TABS",
            panel_rect.x + 16.0 * s,
            layout.eyebrow_y + y_shift + eb_base,
            alpha,
        );

        let theme = *kit.theme();
        let search_rect = crate::elements::kit::Rect {
            x: layout.search.x,
            y: layout.search.y + y_shift,
            w: layout.search.w,
            h: layout.search.h,
        };
        kit.panel(
            search_rect,
            7.0 * s,
            Role::Fg.at(&theme, (0.06 * alpha) as f32),
            Role::Accent.at(&theme, (0.55 * alpha) as f32),
            m.hairline,
        );
        let (s_base, s_h) = kit.text_metrics(
            crate::overlay::controls::LABEL_PT,
            crate::elements::kit::WEIGHT_REGULAR,
        );
        let sy = search_rect.y + (search_rect.h - s_h) * 0.5 + s_base;
        let sx = search_rect.x + 10.0 * s;
        if sw.filter.is_empty() {
            kit.text(
                "Type to filter tabs...",
                [sx, sy],
                crate::overlay::controls::LABEL_PT,
                crate::elements::kit::WEIGHT_REGULAR,
                Role::Dim.at(&theme, (0.55 * alpha) as f32),
            );
        } else {
            kit.text(
                &sw.filter,
                [sx, sy],
                crate::overlay::controls::LABEL_PT,
                crate::elements::kit::WEIGHT_REGULAR,
                Role::Fg.at(&theme, (0.95 * alpha) as f32),
            );
        }

        let (lbl_base, lbl_h) = kit.text_metrics(
            crate::overlay::controls::LABEL_PT,
            crate::overlay::controls::WEIGHT_MEDIUM,
        );
        let (meta_base, meta_h) =
            kit.text_metrics(9.5, crate::elements::kit::WEIGHT_REGULAR);
        if layout.rows.is_empty() {
            let py = search_rect.bottom() + 10.0 * s + (30.0 * s - lbl_h) * 0.5 + lbl_base;
            kit.text(
                "No matching tabs",
                [panel_rect.x + 16.0 * s, py],
                crate::overlay::controls::LABEL_PT,
                crate::elements::kit::WEIGHT_REGULAR,
                Role::Dim.at(&theme, (0.60 * alpha) as f32),
            );
            return;
        }

        let sel = sw.selected.min(layout.rows.len().saturating_sub(1));
        for (pos, &(tab_idx, r)) in layout.rows.iter().enumerate() {
            let Some(item) = tabs.get(tab_idx) else {
                continue;
            };
            let row_rect = crate::elements::kit::Rect {
                x: r.x,
                y: r.y + y_shift,
                w: r.w,
                h: r.h,
            };
            let is_sel = pos == sel;
            if is_sel {
                kit.panel(
                    row_rect,
                    7.0 * s,
                    crate::elements::kit::with_alpha(theme.selection_a(), alpha as f32),
                    Role::Accent.at(&theme, (0.28 * alpha) as f32),
                    m.hairline,
                );
            }
            let badge = format!("{}", tab_idx + 1);
            let bx = row_rect.x + 10.0 * s;
            let by = row_rect.y + (row_rect.h - meta_h) * 0.5 + meta_base;
            kit.text(
                &badge,
                [bx, by],
                9.5,
                crate::elements::kit::WEIGHT_REGULAR,
                Role::Dim.at(&theme, (0.72 * alpha) as f32),
            );
            let mut tx = bx + 18.0 * s;
            let dot_col = match item.activity {
                TabActivity::Running | TabActivity::Progress(_) => {
                    Some(Role::Accent.at(&theme, (0.95 * alpha) as f32))
                }
                TabActivity::Succeeded => Some(Role::Ok.at(&theme, (0.92 * alpha) as f32)),
                TabActivity::Failed => Some(Role::Err.at(&theme, (0.95 * alpha) as f32)),
                TabActivity::Idle => item
                    .accent_color
                    .map(|c| crate::elements::kit::with_alpha(c, (0.90 * alpha) as f32)),
            };
            if let Some(col) = dot_col {
                let ds = (5.0 * s).max(5.0);
                kit.panel(
                    crate::elements::kit::Rect {
                        x: tx,
                        y: row_rect.y + (row_rect.h - ds) * 0.5,
                        w: ds,
                        h: ds,
                    },
                    ds * 0.5,
                    col,
                    0,
                    0.0,
                );
                tx += ds + 7.0 * s;
            }
            let mut right_bound = row_rect.right() - 10.0 * s;
            if item.active {
                let tag = "Active";
                let tw = kit.text_width(tag, 9.5, crate::overlay::controls::WEIGHT_MEDIUM);
                kit.text(
                    tag,
                    [right_bound - tw, by],
                    9.5,
                    crate::overlay::controls::WEIGHT_MEDIUM,
                    Role::Accent.at(&theme, (0.92 * alpha) as f32),
                );
                right_bound -= tw + 10.0 * s;
            }
            let max_w = (right_bound - tx).max(10.0);
            let title = fit_tab_title(
                &mut kit,
                &item.title,
                max_w,
                crate::overlay::controls::LABEL_PT,
                if is_sel || item.active {
                    crate::overlay::controls::WEIGHT_MEDIUM
                } else {
                    crate::elements::kit::WEIGHT_REGULAR
                },
            );
            if !title.is_empty() {
                let py = row_rect.y + (row_rect.h - lbl_h) * 0.5 + lbl_base;
                kit.text(
                    &title,
                    [tx, py],
                    crate::overlay::controls::LABEL_PT,
                    if is_sel || item.active {
                        crate::overlay::controls::WEIGHT_MEDIUM
                    } else {
                        crate::elements::kit::WEIGHT_REGULAR
                    },
                    Role::Fg.at(&theme, (if is_sel { 1.0 } else { 0.86 } * alpha) as f32),
                );
            }
        }
    }

    // ---- Inline GPU Tab Rename -----------------------------------------------

    #[cfg(windows)]
    pub fn open_win_rename(&mut self, tab_idx: usize, current_title: String, now: f64) {
        self.close_win_submodals();
        let dur = self.win_tab_duration(Self::WIN_POPUP_OPEN_SECONDS);
        self.win_rename = Some(WinTabRename {
            tab_idx,
            text: current_title,
            opened_at: now,
            animating: dur > 0.0,
            hovered: None,
        });
        self.chrome_dirty = true;
        if dur > 0.0 {
            self.pacer.note_animation(now, dur);
        }
        self.pacer.wake_once(now);
    }

    #[cfg(windows)]
    pub fn close_win_rename(&mut self, now: f64) {
        if self.win_rename.take().is_some() {
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
    }

    #[cfg(windows)]
    #[must_use]
    pub fn win_rename_open(&self) -> bool {
        self.win_rename.is_some()
    }

    #[cfg(windows)]
    fn win_rename_layout(&self) -> WinRenameLayout {
        let s = self.layout.scale * self.layout.ui_scale;
        let vw = self.layout.viewport[0];
        let vh = self.layout.viewport[1];
        let panel_w = (368.0 * s).min((vw - 24.0 * s).max(220.0));
        let pad_x = 18.0 * s;
        let pad_top = 16.0 * s;
        let eyebrow_h = 16.0 * s;
        let input_h = 32.0 * s;
        let btn_h = 28.0 * s;
        let pad_bottom = 16.0 * s;
        let panel_h = pad_top + eyebrow_h + 8.0 * s + input_h + 16.0 * s + btn_h + pad_bottom;
        let panel = crate::elements::kit::Rect {
            x: ((vw - panel_w) * 0.5).max(8.0),
            y: ((vh - panel_h) * 0.36).max(self.layout.chrome_top + 12.0 * s),
            w: panel_w,
            h: panel_h,
        };
        let input = crate::elements::kit::Rect {
            x: panel.x + pad_x,
            y: panel.y + pad_top + eyebrow_h + 8.0 * s,
            w: panel.w - 2.0 * pad_x,
            h: input_h,
        };
        let save_w = 88.0 * s;
        let cancel_w = 82.0 * s;
        let btn_y = panel.bottom() - pad_bottom - btn_h;
        let save = crate::elements::kit::Rect {
            x: panel.right() - pad_x - save_w,
            y: btn_y,
            w: save_w,
            h: btn_h,
        };
        let cancel = crate::elements::kit::Rect {
            x: save.x - 8.0 * s - cancel_w,
            y: btn_y,
            w: cancel_w,
            h: btn_h,
        };
        WinRenameLayout {
            panel,
            eyebrow_y: panel.y + pad_top,
            input,
            cancel,
            save,
        }
    }

    #[cfg(windows)]
    pub fn win_rename_pointer_move(&mut self, point: [f64; 2], now: f64) -> bool {
        if self.win_rename.is_none() {
            return false;
        }
        let layout = self.win_rename_layout();
        let next = if win_rect_contains(layout.save, point) {
            Some(true)
        } else if win_rect_contains(layout.cancel, point) {
            Some(false)
        } else {
            None
        };
        if let Some(rename) = &mut self.win_rename
            && rename.hovered != next
        {
            rename.hovered = next;
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
        next.is_some()
    }

    #[cfg(windows)]
    pub fn win_rename_click(&mut self, point: [f64; 2], now: f64) -> Option<WinRenameResult> {
        let rename = self.win_rename.as_ref()?.clone();
        let layout = self.win_rename_layout();
        if win_rect_contains(layout.save, point) {
            self.win_rename = None;
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
            Some(WinRenameResult::Commit {
                tab_idx: rename.tab_idx,
                title: rename.text,
            })
        } else if win_rect_contains(layout.cancel, point) || !win_rect_contains(layout.panel, point) {
            self.win_rename = None;
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
            Some(WinRenameResult::Cancel)
        } else {
            None
        }
    }

    #[cfg(windows)]
    pub fn win_rename_key(
        &mut self,
        vk: u16,
        ctrl: bool,
        now: f64,
    ) -> Option<WinRenameResult> {
        const VK_BACK: u16 = 0x08;
        const VK_RETURN: u16 = 0x0D;
        const VK_ESCAPE: u16 = 0x1B;
        const VK_DELETE: u16 = 0x2E;

        let rename = self.win_rename.as_mut()?;
        match vk {
            VK_ESCAPE => {
                self.win_rename = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                Some(WinRenameResult::Cancel)
            }
            VK_RETURN => {
                let res = WinRenameResult::Commit {
                    tab_idx: rename.tab_idx,
                    title: rename.text.clone(),
                };
                self.win_rename = None;
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                Some(res)
            }
            VK_BACK => {
                if ctrl {
                    rename.text.clear();
                } else {
                    rename.text.pop();
                }
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                None
            }
            VK_DELETE | 0x41 if vk == VK_DELETE || ctrl => {
                rename.text.clear();
                self.chrome_dirty = true;
                self.pacer.wake_once(now);
                None
            }
            _ => None,
        }
    }

    #[cfg(windows)]
    pub fn win_rename_char(&mut self, ch: char, now: f64) {
        if ch.is_control() {
            return;
        }
        let Some(rename) = &mut self.win_rename else {
            return;
        };
        if rename.text.chars().count() < 64 {
            rename.text.push(ch);
            self.chrome_dirty = true;
            self.pacer.wake_once(now);
        }
    }

    #[cfg(windows)]
    fn draw_win_rename(&mut self, atlas: &mut mt_atlas::Atlas, now: f64) {
        let Some(rename) = self.win_rename.clone() else {
            return;
        };
        let (alpha, y_shift) = self.modal_entrance(rename.opened_at, rename.animating, now);
        let s = self.layout.scale * self.layout.ui_scale;
        let layout = self.win_rename_layout();
        let m = self.dock_metrics();
        let vw = self.layout.viewport[0];
        let vh = self.layout.viewport[1];
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);

        draw_win_scrim(&mut kit, vw, vh, alpha);
        let panel_rect = crate::elements::kit::Rect {
            x: layout.panel.x,
            y: layout.panel.y + y_shift,
            w: layout.panel.w,
            h: layout.panel.h,
        };
        crate::overlay::controls::panel(&mut kit, panel_rect, 12.0, alpha, s, false);

        let (eb_base, _) = kit.text_metrics(
            crate::overlay::controls::EYEBROW_PT,
            crate::overlay::controls::WEIGHT_MEDIUM,
        );
        crate::overlay::controls::eyebrow(
            &mut kit,
            "RENAME TAB",
            panel_rect.x + 18.0 * s,
            layout.eyebrow_y + y_shift + eb_base,
            alpha,
        );

        let theme = *kit.theme();
        let input_rect = crate::elements::kit::Rect {
            x: layout.input.x,
            y: layout.input.y + y_shift,
            w: layout.input.w,
            h: layout.input.h,
        };
        kit.panel(
            input_rect,
            7.0 * s,
            Role::Fg.at(&theme, (0.06 * alpha) as f32),
            Role::Accent.at(&theme, (0.65 * alpha) as f32),
            m.hairline,
        );
        let (i_base, i_h) = kit.text_metrics(
            crate::overlay::controls::LABEL_PT,
            crate::elements::kit::WEIGHT_REGULAR,
        );
        let iy = input_rect.y + (input_rect.h - i_h) * 0.5 + i_base;
        let ix = input_rect.x + 10.0 * s;
        if rename.text.is_empty() {
            kit.text(
                "Leave empty for shell title",
                [ix, iy],
                crate::overlay::controls::LABEL_PT,
                crate::elements::kit::WEIGHT_REGULAR,
                Role::Dim.at(&theme, (0.55 * alpha) as f32),
            );
        } else {
            let shown = fit_tab_title(
                &mut kit,
                &rename.text,
                (input_rect.w - 22.0 * s).max(16.0),
                crate::overlay::controls::LABEL_PT,
                crate::elements::kit::WEIGHT_REGULAR,
            );
            kit.text(
                &shown,
                [ix, iy],
                crate::overlay::controls::LABEL_PT,
                crate::elements::kit::WEIGHT_REGULAR,
                Role::Fg.at(&theme, (0.96 * alpha) as f32),
            );
            let tw = kit.text_width(
                &shown,
                crate::overlay::controls::LABEL_PT,
                crate::elements::kit::WEIGHT_REGULAR,
            );
            kit.push_shape(crate::shape::ShapeInstance {
                origin: [(ix + tw + 1.5 * s) as f32, (input_rect.y + 7.0 * s) as f32],
                size: [(1.5 * self.layout.scale).max(1.0) as f32, (input_rect.h - 14.0 * s) as f32],
                radius: 0.0,
                stroke_w: 0.0,
                fill: Role::Accent.at(&theme, (0.92 * alpha) as f32),
                stroke_col: 0,
                birth_ms: 0,
                anim: 0,
                square_corners: 0,
            });
        }

        let btn_pt = 11.5;
        draw_win_modal_button(
            &mut kit,
            crate::elements::kit::Rect {
                x: layout.cancel.x,
                y: layout.cancel.y + y_shift,
                w: layout.cancel.w,
                h: layout.cancel.h,
            },
            "Cancel",
            btn_pt,
            alpha,
            s,
            m.hairline,
            rename.hovered == Some(false),
            false,
            false,
        );
        draw_win_modal_button(
            &mut kit,
            crate::elements::kit::Rect {
                x: layout.save.x,
                y: layout.save.y + y_shift,
                w: layout.save.w,
                h: layout.save.h,
            },
            "Rename",
            btn_pt,
            alpha,
            s,
            m.hairline,
            rename.hovered == Some(true),
            true,
            false,
        );
    }

    /// Current device-pixel rect of tab `idx`, if laid out.
    #[cfg(windows)]
    #[must_use]
    pub fn win_tab_rect(&self, idx: usize) -> Option<[f64; 4]> {
        let geom = self.win_tab_strip_geometry(self.clock.now())?;
        geom.slots
            .iter()
            .find(|s| s.tab_index == Some(idx))
            .map(|s| s.rect)
    }

    /// Current device-pixel rect of the `+` button, if laid out.
    #[cfg(windows)]
    #[must_use]
    pub fn win_plus_button_rect(&self) -> Option<[f64; 4]> {
        self.win_tab_strip_geometry(self.clock.now()).map(|g| g.plus)
    }

    /// Hit-tests a device-pixel point against live tabs, close buttons, and `+`.
    #[cfg(windows)]
    #[must_use]
    pub fn win_tab_hit_test(&self, point: [f64; 2]) -> Option<WinTabHit> {
        let geom = self.win_tab_strip_geometry(self.clock.now())?;
        let contains = |r: [f64; 4]| {
            point[0] >= r[0]
                && point[0] < r[0] + r[2]
                && point[1] >= r[1]
                && point[1] < r[1] + r[3]
        };
        for slot in &geom.slots {
            let Some(idx) = slot.tab_index else {
                continue;
            };
            if let Some(cr) = slot.close_rect
                && contains(cr)
            {
                return Some(WinTabHit::Close(idx));
            }
            if contains(slot.rect) {
                return Some(WinTabHit::Tab(idx));
            }
        }
        if contains(geom.plus) {
            return Some(WinTabHit::NewTab);
        }
        None
    }

    /// Updates the hovered Windows 11 caption button (`Minimize`, `Maximize`, `Close`).
    #[cfg(windows)]
    pub fn set_win_caption_hover(&mut self, hover: Option<WinCaptionButton>, now: f64) {
        if self.win_caption_hover == hover {
            return;
        }
        self.win_caption_hover = hover;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    /// Updates the pressed Windows 11 caption button (`Minimize`, `Maximize`, `Close`).
    #[cfg(windows)]
    pub fn set_win_caption_pressed(&mut self, pressed: Option<WinCaptionButton>, now: f64) {
        if self.win_caption_pressed == pressed {
            return;
        }
        self.win_caption_pressed = pressed;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    /// Updates whether the host Win32 window is active (dims titlebar controls when inactive).
    #[cfg(windows)]
    pub fn set_win_window_active(&mut self, active: bool, now: f64) {
        if self.win_window_active == active {
            return;
        }
        self.win_window_active = active;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    /// Updates active tab drag state `(tab_idx, dx_px)` for drag-to-reorder rendering.
    #[cfg(windows)]
    pub fn set_win_tab_drag(&mut self, drag: Option<(usize, f64)>, now: f64) {
        if self.win_tab_drag == drag {
            return;
        }
        self.win_tab_drag = drag;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    /// Returns the live tab index whose midpoint `center_x` lands in, for drag-to-reorder.
    #[cfg(windows)]
    #[must_use]
    pub fn win_tab_drop_index(&self, center_x: f64) -> Option<usize> {
        let geom = self.win_tab_strip_geometry(self.clock.now())?;
        let mut live: Vec<(usize, f64)> = geom
            .slots
            .iter()
            .filter_map(|s| s.tab_index.map(|idx| (idx, s.rect[0] + s.rect[2] * 0.5)))
            .collect();
        if live.len() <= 1 {
            return None;
        }
        live.sort_by(|a, b| a.1.total_cmp(&b.1));
        live.iter()
            .min_by(|a, b| (a.1 - center_x).abs().total_cmp(&(b.1 - center_x).abs()))
            .map(|(idx, _)| *idx)
    }

    /// Updates whether the Windows window is maximized (switches Maximize/Restore icon and top padding).
    #[cfg(windows)]
    pub fn set_win_maximized(&mut self, maximized: bool, now: f64) {
        if self.win_maximized == maximized {
            return;
        }
        self.win_maximized = maximized;
        self.chrome_dirty = true;
        self.pacer.wake_once(now);
    }

    /// Returns the merged Windows header height in device pixels.
    #[cfg(windows)]
    #[must_use]
    pub fn win_header_height(&self) -> f64 {
        self.header_control_height()
    }

    /// Hit-tests a device-pixel point against the top-right Windows 11 caption buttons.
    #[cfg(windows)]
    #[must_use]
    pub fn win_caption_hit_test(&self, point: [f64; 2]) -> Option<WinCaptionButton> {
        let rects = win_caption_button_rects(
            self.layout.viewport[0],
            self.header_control_height(),
            self.layout.scale,
        )?;
        let contains = |r: [f64; 4]| {
            point[0] >= r[0]
                && point[0] < r[0] + r[2]
                && point[1] >= r[1]
                && point[1] < r[1] + r[3]
        };
        if contains(rects.minimize) {
            Some(WinCaptionButton::Minimize)
        } else if contains(rects.maximize) {
            Some(WinCaptionButton::Maximize)
        } else if contains(rects.close) {
            Some(WinCaptionButton::Close)
        } else {
            None
        }
    }

    #[cfg(windows)]
    fn draw_win_caption_buttons(&mut self, atlas: &mut mt_atlas::Atlas) {
        if !self.header_visible {
            return;
        }
        let scale = self.layout.scale;
        let header_h = self.layout.chrome_top.round().max(self.header_control_height());
        let Some(rects) = win_caption_button_rects(self.layout.viewport[0], header_h, scale) else {
            return;
        };
        let hover = self.win_caption_hover;
        let pressed = self.win_caption_pressed;
        let win_active = self.win_window_active;
        let maximized = self.win_maximized;
        let theme = self.theme;
        let m = self.dock_metrics().with_device_scale(scale);
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        let stroke_w = (1.0 * scale).max(1.0);
        let header_bg = if theme.material.is_some() {
            theme.bg
        } else {
            theme.bg_up()
        };

        let draw_hover_bg = |kit: &mut Kit<'_>, rect: [f64; 4], fill: u32| {
            kit.push_shape(crate::shape::ShapeInstance {
                origin: [rect[0] as f32, rect[1] as f32],
                size: [rect[2] as f32, rect[3] as f32],
                radius: 0.0,
                stroke_w: 0.0,
                fill,
                stroke_col: 0,
                birth_ms: 0,
                anim: 0,
                square_corners: 0,
            });
        };

        let base_ink_alpha = if win_active { 0.80 } else { 0.42 };
        let button_fill = |btn: WinCaptionButton| {
            if pressed == Some(btn) {
                Some(Role::Fg.at(&theme, 0.14))
            } else if hover == Some(btn) {
                Some(Role::Fg.at(&theme, 0.08))
            } else {
                None
            }
        };

        // Minimize
        if let Some(bg) = button_fill(WinCaptionButton::Minimize) {
            draw_hover_bg(&mut kit, rects.minimize, bg);
        }
        let min_hov = hover == Some(WinCaptionButton::Minimize) || pressed == Some(WinCaptionButton::Minimize);
        let min_ink = Role::Fg.at(&theme, if min_hov { 0.86 } else { base_ink_alpha });
        let glyph_w = (10.0 * scale).round().max(8.0);
        let min_x = rects.minimize[0] + (rects.minimize[2] - glyph_w) * 0.5;
        let min_y = rects.minimize[1] + (rects.minimize[3] - stroke_w) * 0.5;
        kit.push_shape(crate::shape::ShapeInstance {
            origin: [min_x as f32, min_y as f32],
            size: [glyph_w as f32, stroke_w as f32],
            radius: 0.0,
            stroke_w: 0.0,
            fill: min_ink,
            stroke_col: 0,
            birth_ms: 0,
            anim: 0,
            square_corners: 0,
        });

        // Maximize / Restore
        let max_hov = hover == Some(WinCaptionButton::Maximize) || pressed == Some(WinCaptionButton::Maximize);
        let max_bg_opt = button_fill(WinCaptionButton::Maximize);
        let max_bg = max_bg_opt.unwrap_or(header_bg);
        if let Some(bg) = max_bg_opt {
            draw_hover_bg(&mut kit, rects.maximize, bg);
        }
        let max_ink = Role::Fg.at(&theme, if max_hov { 0.86 } else { base_ink_alpha });
        if maximized {
            let box_s = (8.0 * scale).round().max(6.0);
            let off = (2.0 * scale).round().max(2.0);
            let fx = rects.maximize[0] + (rects.maximize[2] - (box_s + off)) * 0.5;
            let fy = rects.maximize[1] + (rects.maximize[3] - (box_s + off)) * 0.5 + off;
            kit.push_shape(crate::shape::ShapeInstance {
                origin: [(fx + off) as f32, (fy - off) as f32],
                size: [box_s as f32, box_s as f32],
                radius: (1.0 * scale) as f32,
                stroke_w: stroke_w as f32,
                fill: 0,
                stroke_col: Role::Fg.at(&theme, if max_hov { 0.65 } else { base_ink_alpha * 0.8 }),
                birth_ms: 0,
                anim: 0,
                square_corners: 0,
            });
            kit.push_shape(crate::shape::ShapeInstance {
                origin: [fx as f32, fy as f32],
                size: [box_s as f32, box_s as f32],
                radius: (1.0 * scale) as f32,
                stroke_w: stroke_w as f32,
                fill: crate::elements::kit::with_alpha(max_bg, 1.0),
                stroke_col: max_ink,
                birth_ms: 0,
                anim: 0,
                square_corners: 0,
            });
        } else {
            let box_s = (9.5 * scale).round().max(8.0);
            let bx = rects.maximize[0] + (rects.maximize[2] - box_s) * 0.5;
            let by = rects.maximize[1] + (rects.maximize[3] - box_s) * 0.5;
            kit.push_shape(crate::shape::ShapeInstance {
                origin: [bx as f32, by as f32],
                size: [box_s as f32, box_s as f32],
                radius: (1.0 * scale) as f32,
                stroke_w: stroke_w as f32,
                fill: 0,
                stroke_col: max_ink,
                birth_ms: 0,
                anim: 0,
                square_corners: 0,
            });
        }

        // Close
        let close_pressed = pressed == Some(WinCaptionButton::Close);
        let close_hov = hover == Some(WinCaptionButton::Close);
        if close_pressed {
            draw_hover_bg(&mut kit, rects.close, 0xB226_19FF);
        } else if close_hov {
            draw_hover_bg(&mut kit, rects.close, 0xC42B_1CFF);
        }
        let (x_base, x_h) = kit.text_metrics(13.5, crate::elements::kit::WEIGHT_REGULAR);
        let xw = kit.text_width("\u{00D7}", 13.5, crate::elements::kit::WEIGHT_REGULAR);
        let cx = rects.close[0] + (rects.close[2] - xw) * 0.5;
        let cy = rects.close[1] + (rects.close[3] - x_h) * 0.5 + x_base;
        let close_ink = if close_hov || close_pressed {
            0xFFFF_FFFF
        } else {
            Role::Fg.at(&theme, base_ink_alpha)
        };
        kit.text(
            "\u{00D7}",
            [cx, cy],
            13.5,
            crate::elements::kit::WEIGHT_REGULAR,
            close_ink,
        );
    }

    #[cfg(windows)]
    fn win_tab_strip_geometry(&self, now: f64) -> Option<WinTabStripGeometry> {
        if !self.header_visible || !self.win_tabs_visible || self.win_tabs.is_empty() {
            return None;
        }
        let header_h = self
            .layout
            .chrome_top
            .round()
            .max(self.header_control_height());
        let viewport_w = self.layout.viewport[0];
        if header_h <= 0.0 || viewport_w <= 0.0 {
            return None;
        }
        let scale = self.layout.scale;
        let s = scale * self.layout.ui_scale;
        // Leave clear draggable titlebar space before the Settings gear & caption buttons.
        let right_limit = settings_button_geometry(viewport_w, header_h, scale)
            .map_or(
                (viewport_w - (WIN_CAPTION_TOTAL_W_PT + 36.0) * scale).max(0.0),
                |g| (g.hit[0] - 32.0 * s).max(0.0),
            );
        let left_x = 8.0 * s;
        if right_limit <= left_x + 48.0 * s {
            return None;
        }

        let top_pad = if self.win_maximized {
            (3.0 * scale).round()
        } else {
            (6.0 * scale).round()
        };
        let tab_h = (header_h - top_pad).max((20.0 * scale).round());
        let plus_s = (26.0 * s).min(tab_h - 4.0 * scale).max(18.0 * scale);
        let plus_y = top_pad + (tab_h - plus_s) * 0.5;
        let tail_gap = 6.0 * s;
        let tab_gap = 2.0 * s;

        let open_dur = self.win_tab_duration(Self::WIN_TAB_OPEN_SECONDS);
        let close_dur = self.win_tab_duration(Self::WIN_TAB_CLOSE_SECONDS);
        let n = self.win_tabs.len();

        struct PendingSlot {
            tab_index: Option<usize>,
            closing_idx: Option<usize>,
            weight: f64,
            alpha: f64,
            y_offset: f64,
        }

        let mut pending: Vec<PendingSlot> = Vec::with_capacity(n + self.win_tab_motion.closing.len());
        let push_closing = |pending: &mut Vec<PendingSlot>, target: usize| {
            for (ci, c) in self.win_tab_motion.closing.iter().enumerate() {
                if c.insert_idx.min(n) == target && close_dur > 0.0 {
                    let t = ((now - c.start) / close_dur).clamp(0.0, 1.0);
                    let ease = crate::motion::ease_in_out_cubic(t);
                    let weight = (1.0 - ease).max(0.0);
                    if weight > 0.005 {
                        pending.push(PendingSlot {
                            tab_index: None,
                            closing_idx: Some(ci),
                            weight,
                            alpha: weight,
                            y_offset: ease * 4.0 * s,
                        });
                    }
                }
            }
        };

        for (i, item) in self.win_tabs.iter().enumerate() {
            push_closing(&mut pending, i);
            let (weight, alpha, y_offset) = if open_dur > 0.0
                && let Some((_, start)) = self.win_tab_motion.opening.iter().find(|(id, _)| *id == item.id)
            {
                let t = ((now - *start) / open_dur).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - t).powi(3);
                (ease.max(0.02), ease, (1.0 - ease) * 5.0 * s)
            } else {
                (1.0, 1.0, 0.0)
            };
            pending.push(PendingSlot {
                tab_index: Some(i),
                closing_idx: None,
                weight,
                alpha,
                y_offset,
            });
        }
        push_closing(&mut pending, n);

        let total_weight = pending.iter().map(|p| p.weight).sum::<f64>().max(0.01);
        let gaps_weight = (total_weight - 1.0).max(0.0);
        let max_tabs_w = (right_limit - left_x - tail_gap - plus_s - tab_gap * gaps_weight).max(0.0);
        let raw_unit = max_tabs_w / total_weight;
        let min_unit = (64.0 * s).min(raw_unit.max(0.0));
        let unit_w = raw_unit.clamp(min_unit, 224.0 * s);

        let close_s = (18.0 * s).clamp(14.0 * scale, tab_h - 6.0 * scale);
        let close_inset = 7.0 * s;

        let mut slots = Vec::with_capacity(pending.len());
        let mut cur_x = left_x;
        let last_idx = pending.len().saturating_sub(1);
        for (pi, slot) in pending.into_iter().enumerate() {
            let slot_w = (unit_w * slot.weight).max(2.0);
            let y = top_pad + slot.y_offset;
            let rect = [cur_x, y, slot_w, (tab_h - slot.y_offset).max(4.0)];
            let close_rect = if slot.tab_index.is_some() && slot_w >= close_s + 26.0 * s {
                let cx = (cur_x + slot_w - close_s - close_inset).max(cur_x + 2.0 * scale);
                let cy = y + (rect[3] - close_s) * 0.5;
                Some([cx, cy, close_s, close_s])
            } else {
                None
            };
            slots.push(WinTabVisualSlot {
                tab_index: slot.tab_index,
                closing_idx: slot.closing_idx,
                rect,
                close_rect,
                alpha: slot.alpha,
            });
            cur_x += slot_w + if pi < last_idx { tab_gap * slot.weight } else { 0.0 };
        }

        let plus_x = (cur_x + tail_gap).clamp(left_x, (right_limit - plus_s).max(left_x));
        Some(WinTabStripGeometry {
            slots,
            plus: [plus_x, plus_y, plus_s, plus_s],
        })
    }

    #[cfg(windows)]
    fn draw_win_tab_strip(&mut self, atlas: &mut mt_atlas::Atlas) {
        let now = self.clock.now();
        let Some(geom) = self.win_tab_strip_geometry(now) else {
            return;
        };
        let s = self.layout.scale * self.layout.ui_scale;
        let tab_radius = 8.0 * s;
        let hover_radius = 6.0 * s;
        let bottom_square =
            crate::shape::corners::BOTTOM_LEFT | crate::shape::corners::BOTTOM_RIGHT;
        let scale = self.layout.scale;
        let m = self.dock_metrics().with_device_scale(scale);
        let items = self.win_tabs.clone();
        let closing = self.win_tab_motion.closing.clone();
        let hover = self.win_tab_hover;
        let indicator_from = self.win_tab_motion.indicator_from;
        let switch_dur = self.win_tab_duration(Self::WIN_TAB_SWITCH_SECONDS);
        let plus_press_start = self.win_tab_motion.plus_press_start;
        let theme = self.theme;
        let win_active = self.win_window_active;
        let inactive_dim = if win_active { 1.0 } else { 0.68 };
        let drag_state = self.win_tab_drag;
        let header_h = self.layout.chrome_top.round().max(self.header_control_height());
        let rule_h = (0.5 * scale).max(1.0).ceil();
        let seam_h = rule_h + 2.0;
        let mut kit = Kit::new(atlas, &mut self.ui_faces, &mut self.top, &self.theme, m);
        let (lbl_base, lbl_h) = kit.text_metrics(10.5, crate::elements::kit::WEIGHT_REGULAR);
        let (btn_base, btn_h) = kit.text_metrics(13.0, crate::elements::kit::WEIGHT_REGULAR);
        let (close_base, close_h) = kit.text_metrics(10.5, crate::elements::kit::WEIGHT_REGULAR);

        let min_strip_x = geom.slots.first().map_or(0.0, |s| s.rect[0]);
        let max_strip_x = geom
            .slots
            .iter()
            .map(|s| s.rect[0] + s.rect[2])
            .fold(min_strip_x, f64::max);

        // Draw non-dragged tabs first so an actively dragged tab floats cleanly above neighbors.
        let mut order: Vec<usize> = (0..geom.slots.len()).collect();
        if let Some((drag_idx, _)) = drag_state {
            order.sort_by_key(|&pos| geom.slots[pos].tab_index == Some(drag_idx));
        }

        let mut active_target_rect: Option<[f64; 4]> = None;

        for slot_pos in order {
            let slot = &geom.slots[slot_pos];
            let alpha = (slot.alpha.clamp(0.0, 1.0) * f64::from(inactive_dim)) as f32;
            let raw_alpha = slot.alpha.clamp(0.0, 1.0) as f32;
            let dx = if let (Some(idx), Some((drag_idx, raw_dx))) = (slot.tab_index, drag_state)
                && idx == drag_idx
            {
                let max_x = (max_strip_x - slot.rect[2]).max(min_strip_x);
                let shifted_x = (slot.rect[0] + raw_dx).clamp(min_strip_x, max_x);
                shifted_x - slot.rect[0]
            } else {
                0.0
            };
            let shifted_close_rect = slot.close_rect.map(|cr| [cr[0] + dx, cr[1], cr[2], cr[3]]);
            let rect = crate::elements::kit::Rect {
                x: slot.rect[0] + dx,
                y: slot.rect[1],
                w: slot.rect[2],
                h: slot.rect[3],
            };

            if let Some(ci) = slot.closing_idx
                && let Some(ghost) = closing.get(ci)
            {
                if ghost.was_active {
                    let sx = rect.x.round();
                    let sy = rect.y.round();
                    let sw = rect.w.round().max(2.0);
                    let sh = (header_h - sy).max(4.0);
                    kit.push_shape(crate::shape::ShapeInstance {
                        origin: [sx as f32, sy as f32],
                        size: [sw as f32, (sh + seam_h) as f32],
                        radius: tab_radius as f32,
                        stroke_w: m.hairline as f32,
                        fill: crate::elements::kit::with_alpha(theme.bg, raw_alpha),
                        stroke_col: crate::elements::kit::with_alpha(theme.line2(), raw_alpha),
                        birth_ms: 0,
                        anim: 0,
                        square_corners: bottom_square,
                    });
                } else {
                    kit.panel(
                        crate::elements::kit::Rect {
                            x: rect.x + 2.0 * s,
                            y: rect.y + 2.0 * scale,
                            w: (rect.w - 4.0 * s).max(1.0),
                            h: (rect.h - 4.0 * scale).max(1.0),
                        },
                        hover_radius,
                        Role::Fg.at(&theme, 0.05 * raw_alpha),
                        0,
                        0.0,
                    );
                }
                let text_x = rect.x + 11.0 * s;
                let max_title_w = (rect.right() - 8.0 * s - text_x).max(0.0);
                if max_title_w > 10.0 * s && !ghost.title.is_empty() {
                    let w = if ghost.was_active {
                        crate::overlay::controls::WEIGHT_MEDIUM
                    } else {
                        crate::elements::kit::WEIGHT_REGULAR
                    };
                    let fitted = fit_tab_title(&mut kit, &ghost.title, max_title_w, 10.5, w);
                    if !fitted.is_empty() {
                        let py = rect.y + (rect.h - lbl_h) * 0.5 + lbl_base;
                        kit.text(
                            &fitted,
                            [text_x, py],
                            10.5,
                            w,
                            Role::Dim.at(&theme, 0.80 * alpha),
                        );
                    }
                }
                continue;
            }

            let Some(idx) = slot.tab_index else {
                continue;
            };
            let Some(item) = items.get(idx) else {
                continue;
            };
            let shifted_slot_rect = [rect.x, rect.y, rect.w, rect.h];
            if item.active {
                active_target_rect = Some(shifted_slot_rect);
            }

            let is_dragged = drag_state.is_some_and(|(di, _)| di == idx);
            let tab_hov = is_dragged
                || matches!(hover, Some(WinTabHit::Tab(h) | WinTabHit::Close(h)) if h == idx);
            let close_hov = hover == Some(WinTabHit::Close(idx));

            if item.active {
                let active_fill = if theme.material.is_some() {
                    crate::elements::kit::with_alpha(theme.bg, 0.90 * raw_alpha)
                } else {
                    crate::elements::kit::with_alpha(theme.bg, raw_alpha)
                };
                // Snap active tab box to device pixels and extend past the header rule to eliminate 150% DPI 1 px seams.
                let ax = rect.x.round();
                let ay = rect.y.round();
                let aw = rect.w.round().max(2.0);
                let ah = (header_h - ay).max(4.0);
                kit.push_shape(crate::shape::ShapeInstance {
                    origin: [ax as f32, ay as f32],
                    size: [aw as f32, (ah + seam_h) as f32],
                    radius: tab_radius as f32,
                    stroke_w: m.hairline as f32,
                    fill: active_fill,
                    stroke_col: crate::elements::kit::with_alpha(theme.line2(), raw_alpha),
                    birth_ms: 0,
                    anim: 0,
                    square_corners: bottom_square,
                });
                // Mask bottom border & header hairline continuously across 100%/125%/150%/175% DPI scales.
                if aw > 2.0 * m.hairline + 2.0 {
                    kit.push_shape(crate::shape::ShapeInstance {
                        origin: [
                            (ax + m.hairline) as f32,
                            (header_h - m.hairline) as f32,
                        ],
                        size: [
                            (aw - 2.0 * m.hairline) as f32,
                            (seam_h + m.hairline * 2.0) as f32,
                        ],
                        radius: 0.0,
                        stroke_w: 0.0,
                        fill: active_fill,
                        stroke_col: 0,
                        birth_ms: 0,
                        anim: 0,
                        square_corners: 0,
                    });
                }
            } else {
                if tab_hov {
                    kit.panel(
                        crate::elements::kit::Rect {
                            x: rect.x + 2.0 * s,
                            y: rect.y + 2.0 * scale,
                            w: (rect.w - 4.0 * s).max(1.0),
                            h: (rect.h - 4.0 * scale).max(1.0),
                        },
                        hover_radius,
                        Role::Fg.at(&theme, 0.075 * raw_alpha),
                        0,
                        0.0,
                    );
                }
                // Subtle vertical divider between adjacent inactive unhovered tabs.
                let next_is_active_or_hov = geom
                    .slots
                    .get(slot_pos + 1)
                    .and_then(|next| next.tab_index)
                    .is_some_and(|ni| {
                        items.get(ni).is_some_and(|it| it.active)
                            || drag_state.is_some_and(|(di, _)| di == ni)
                            || matches!(hover, Some(WinTabHit::Tab(h) | WinTabHit::Close(h)) if h == ni)
                    });
                if !tab_hov && !is_dragged && slot_pos + 1 < geom.slots.len() && !next_is_active_or_hov {
                    let div_h = (16.0 * s).min(rect.h - 8.0 * scale).max(6.0);
                    kit.push_shape(crate::shape::ShapeInstance {
                        origin: [
                            (rect.right() + 0.5 * s) as f32,
                            (rect.y + (rect.h - div_h) * 0.5) as f32,
                        ],
                        size: [(1.0 * scale).max(1.0) as f32, div_h as f32],
                        radius: 0.0,
                        stroke_w: 0.0,
                        fill: crate::elements::kit::with_alpha(theme.line(), raw_alpha),
                        stroke_col: 0,
                        birth_ms: 0,
                        anim: 0,
                        square_corners: 0,
                    });
                }
            }

            if let Some(col) = item.accent_color
                && rect.w > 24.0 * s
            {
                let bar_a = if item.active { 0.95 } else { 0.55 } * raw_alpha;
                let bar_h = (2.5 * s).max(2.0);
                kit.panel(
                    crate::elements::kit::Rect {
                        x: rect.x + 10.0 * s,
                        y: rect.y + 1.0 * scale,
                        w: (rect.w - 20.0 * s).max(4.0),
                        h: bar_h,
                    },
                    bar_h * 0.5,
                    crate::elements::kit::with_alpha(col, bar_a),
                    0,
                    0.0,
                );
            }

            let mut text_x = rect.x + 11.0 * s;
            let dot_color = match item.activity {
                TabActivity::Running | TabActivity::Progress(_) => {
                    Some(Role::Accent.at(&theme, 0.95 * alpha))
                }
                TabActivity::Succeeded => Some(Role::Ok.at(&theme, 0.92 * alpha)),
                TabActivity::Failed => Some(Role::Err.at(&theme, 0.95 * alpha)),
                TabActivity::Idle => item
                    .accent_color
                    .map(|c| crate::elements::kit::with_alpha(c, 0.90 * alpha)),
            };
            if let Some(dot_col) = dot_color
                && rect.w > 24.0 * s
            {
                let dot_s = (5.0 * s).max(5.0);
                kit.panel(
                    crate::elements::kit::Rect {
                        x: text_x,
                        y: rect.y + (rect.h - dot_s) * 0.5,
                        w: dot_s,
                        h: dot_s,
                    },
                    dot_s * 0.5,
                    dot_col,
                    0,
                    0.0,
                );
                text_x += dot_s + 7.0 * s;
            }

            let show_close = (item.active || tab_hov || items.len() > 1) && shifted_close_rect.is_some();
            let right_bound = if let Some(cr) = shifted_close_rect.filter(|_| show_close) {
                cr[0] - 4.0 * s
            } else {
                rect.right() - 10.0 * s
            };
            let max_title_w = (right_bound - text_x).max(0.0);
            let weight = if item.active {
                crate::overlay::controls::WEIGHT_MEDIUM
            } else {
                crate::elements::kit::WEIGHT_REGULAR
            };
            let title_col = if item.active {
                Role::Fg.at(&theme, 0.96 * alpha)
            } else if tab_hov {
                Role::Fg.at(&theme, 0.88 * alpha)
            } else {
                Role::Dim.at(&theme, 0.86 * alpha)
            };

            if max_title_w > 6.0 * s && !item.title.is_empty() {
                let fitted = fit_tab_title(&mut kit, &item.title, max_title_w, 10.5, weight);
                if !fitted.is_empty() {
                    let py = rect.y + (rect.h - lbl_h) * 0.5 + lbl_base;
                    kit.text(&fitted, [text_x, py], 10.5, weight, title_col);
                }
            }

            if show_close
                && let Some(cr) = shifted_close_rect
            {
                let c_rect = crate::elements::kit::Rect {
                    x: cr[0],
                    y: cr[1],
                    w: cr[2],
                    h: cr[3],
                };
                if close_hov {
                    kit.panel(
                        c_rect,
                        4.0 * s,
                        Role::Fg.at(&theme, 0.12 * raw_alpha),
                        0,
                        0.0,
                    );
                }
                let xw = kit.text_width("\u{00D7}", 10.5, crate::elements::kit::WEIGHT_REGULAR);
                let cx = c_rect.x + (c_rect.w - xw) * 0.5;
                let cy = c_rect.y + (c_rect.h - close_h) * 0.5 + close_base;
                let cc = if close_hov {
                    Role::Fg.at(&theme, 0.96 * alpha)
                } else if item.active || tab_hov {
                    Role::Dim.at(&theme, 0.82 * alpha)
                } else {
                    Role::Dim.at(&theme, 0.55 * alpha)
                };
                kit.text(
                    "\u{00D7}",
                    [cx, cy],
                    10.5,
                    crate::elements::kit::WEIGHT_REGULAR,
                    cc,
                );
            }
        }

        // Gliding active tab top accent cap (tracks active/dragged tab cleanly, dims when unfocused).
        if let Some([tx, ty, tw, _]) = active_target_rect {
            let (ix, iw) = if drag_state.is_none()
                && let Some((fx, fw, start)) = indicator_from
                && switch_dur > 0.0
            {
                let t = ((now - start) / switch_dur).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - t).powi(3);
                (fx + (tx - fx) * ease, fw + (tw - fw) * ease)
            } else {
                (tx, tw)
            };
            let bar_h = (2.0 * scale).max(2.0);
            let bar_w = (iw - 20.0 * s).max(4.0);
            if iw > 24.0 * s {
                kit.panel(
                    crate::elements::kit::Rect {
                        x: ix + (iw - bar_w) * 0.5,
                        y: ty.round() + m.hairline,
                        w: bar_w,
                        h: bar_h,
                    },
                    bar_h * 0.5,
                    Role::Accent.at(&theme, if win_active { 0.85 } else { 0.40 }),
                    0,
                    0.0,
                );
            }
        }

        // Clean borderless Windows Terminal `+` button (long-press or right-click opens shell picker).
        let plus_rect = crate::elements::kit::Rect {
            x: geom.plus[0],
            y: geom.plus[1],
            w: geom.plus[2],
            h: geom.plus[3],
        };
        let is_hov = hover == Some(WinTabHit::NewTab);
        let hold_frac = plus_press_start
            .map(|start| ((now - start) / Self::WIN_PLUS_HOLD_SECONDS).clamp(0.0, 1.0) as f32)
            .unwrap_or(0.0);
        if plus_press_start.is_some() {
            kit.panel(
                plus_rect,
                hover_radius,
                Role::Accent.at(&theme, 0.14 + 0.24 * hold_frac),
                Role::Accent.at(&theme, 0.45 + 0.40 * hold_frac),
                m.hairline,
            );
        } else if is_hov {
            kit.panel(
                plus_rect,
                hover_radius,
                Role::Fg.at(&theme, 0.08),
                0,
                0.0,
            );
        }
        if hold_frac > 0.0 {
            let bar_h = (2.0 * scale).max(2.0);
            kit.panel(
                crate::elements::kit::Rect {
                    x: plus_rect.x + 3.0 * s,
                    y: plus_rect.bottom() - bar_h,
                    w: ((plus_rect.w - 6.0 * s) * f64::from(hold_frac)).max(bar_h),
                    h: bar_h,
                },
                bar_h * 0.5,
                Role::Accent.at(&theme, 0.95),
                0,
                0.0,
            );
        }
        let sw = kit.text_width("+", 13.0, crate::elements::kit::WEIGHT_REGULAR);
        let tx = plus_rect.x + (plus_rect.w - sw) * 0.5;
        let ty = plus_rect.y + (plus_rect.h - btn_h) * 0.5 + btn_base;
        let ink = if plus_press_start.is_some() {
            Role::Accent.at(&theme, 0.98)
        } else if is_hov {
            Role::Fg.at(&theme, 0.96 * inactive_dim)
        } else {
            Role::Fg.at(&theme, 0.78 * inactive_dim)
        };
        kit.text("+", [tx, ty], 13.0, crate::elements::kit::WEIGHT_REGULAR, ink);
    }
}

#[cfg(windows)]
struct WinCaptionRects {
    minimize: [f64; 4],
    maximize: [f64; 4],
    close: [f64; 4],
}

#[cfg(windows)]
fn win_caption_button_rects(
    viewport_w: f64,
    header_h: f64,
    scale: f64,
) -> Option<WinCaptionRects> {
    let btn_w = WIN_CAPTION_BUTTON_W_PT * scale;
    let total_w = btn_w * 3.0;
    if viewport_w < total_w || header_h <= 0.0 {
        return None;
    }
    let x0 = viewport_w - total_w;
    Some(WinCaptionRects {
        minimize: [x0, 0.0, btn_w, header_h],
        maximize: [x0 + btn_w, 0.0, btn_w, header_h],
        close: [x0 + btn_w * 2.0, 0.0, btn_w, header_h],
    })
}

#[cfg(windows)]
struct WinTabVisualSlot {
    tab_index: Option<usize>,
    closing_idx: Option<usize>,
    rect: [f64; 4],
    close_rect: Option<[f64; 4]>,
    alpha: f64,
}

#[cfg(windows)]
struct WinTabStripGeometry {
    slots: Vec<WinTabVisualSlot>,
    plus: [f64; 4],
}

#[cfg(windows)]
fn win_rect_contains(r: crate::elements::kit::Rect, point: [f64; 2]) -> bool {
    point[0] >= r.x && point[0] < r.right() && point[1] >= r.y && point[1] < r.bottom()
}

#[cfg(windows)]
struct WinPopupLayout {
    panel: crate::elements::kit::Rect,
    eyebrow_y: Option<f64>,
    separators: Vec<f64>,
    rows: Vec<(usize, crate::elements::kit::Rect)>,
}

#[cfg(windows)]
fn next_enabled_popup_index(
    items: &[WinPopupItem],
    current: Option<usize>,
    dir: isize,
) -> Option<usize> {
    let n = items.len();
    if n == 0 || !items.iter().any(|i| i.enabled) {
        return None;
    }
    let start = match current {
        Some(idx) => idx,
        None if dir >= 0 => n - 1,
        None => 0,
    };
    for step in 1..=n {
        let candidate = ((start as isize + dir * step as isize).rem_euclid(n as isize)) as usize;
        if items[candidate].enabled {
            return Some(candidate);
        }
    }
    None
}

#[cfg(windows)]
fn draw_win_scrim(kit: &mut Kit<'_>, vw: f64, vh: f64, alpha: f64) {
    kit.push_shape(crate::shape::ShapeInstance {
        origin: [0.0, 0.0],
        size: [vw as f32, vh as f32],
        radius: 0.0,
        stroke_w: 0.0,
        fill: crate::elements::kit::with_alpha(0x0000_00FF, (0.45 * alpha) as f32),
        stroke_col: 0,
        birth_ms: 0,
        anim: 0,
        square_corners: 0,
    });
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn draw_win_modal_button(
    kit: &mut Kit<'_>,
    rect: crate::elements::kit::Rect,
    label: &str,
    size_pt: f64,
    alpha: f64,
    s: f64,
    hairline: f64,
    hovered: bool,
    focused: bool,
    destructive: bool,
) {
    let theme = *kit.theme();
    let (base, line_h) = kit.text_metrics(size_pt, crate::overlay::controls::WEIGHT_MEDIUM);
    let fill = if destructive {
        Role::Err.at(&theme, (if hovered { 0.92 } else { 0.78 } * alpha) as f32)
    } else if focused {
        Role::Accent.at(&theme, (if hovered { 0.34 } else { 0.22 } * alpha) as f32)
    } else {
        Role::Fg.at(&theme, (if hovered { 0.14 } else { 0.07 } * alpha) as f32)
    };
    let stroke = if destructive {
        if focused {
            Role::Fg.at(&theme, (0.70 * alpha) as f32)
        } else {
            0
        }
    } else if focused {
        Role::Accent.at(&theme, (0.65 * alpha) as f32)
    } else {
        crate::elements::kit::with_alpha(theme.line2(), alpha as f32)
    };
    let sw = if destructive && !focused { 0.0 } else { hairline };
    kit.panel(rect, 6.0 * s, fill, stroke, sw);
    let lw = kit.text_width(label, size_pt, crate::overlay::controls::WEIGHT_MEDIUM);
    let fg = if destructive {
        crate::elements::kit::with_alpha(0xFFFF_FFFF, alpha as f32)
    } else {
        Role::Fg.at(&theme, (0.94 * alpha) as f32)
    };
    kit.text(
        label,
        [rect.x + (rect.w - lw) * 0.5, rect.y + (rect.h - line_h) * 0.5 + base],
        size_pt,
        crate::overlay::controls::WEIGHT_MEDIUM,
        fg,
    );
}

#[cfg(windows)]
struct WinSwitcherLayout {
    panel: crate::elements::kit::Rect,
    eyebrow_y: f64,
    search: crate::elements::kit::Rect,
    rows: Vec<(usize, crate::elements::kit::Rect)>,
}

#[cfg(windows)]
struct WinRenameLayout {
    panel: crate::elements::kit::Rect,
    eyebrow_y: f64,
    input: crate::elements::kit::Rect,
    cancel: crate::elements::kit::Rect,
    save: crate::elements::kit::Rect,
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WinConfirmHit {
    Confirm,
    Cancel,
    Panel,
    Outside,
}

#[cfg(windows)]
struct WinConfirmLayout {
    panel: crate::elements::kit::Rect,
    detail_lines: Vec<String>,
    cancel: crate::elements::kit::Rect,
    confirm: crate::elements::kit::Rect,
}

#[cfg(windows)]
fn wrap_dialog_lines(
    kit: &mut Kit<'_>,
    text: &str,
    max_w: f64,
    size_pt: f64,
    weight: f64,
) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            if cur.is_empty() {
                cur.push_str(word);
                continue;
            }
            let cand = format!("{cur} {word}");
            if kit.text_width(&cand, size_pt, weight) <= max_w {
                cur = cand;
            } else {
                lines.push(cur);
                cur = word.to_owned();
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    lines
}

#[cfg(windows)]
fn fit_tab_title(
    kit: &mut Kit<'_>,
    title: &str,
    max_w: f64,
    size_pt: f64,
    weight: f64,
) -> String {
    if kit.text_width(title, size_pt, weight) <= max_w {
        return title.to_owned();
    }
    let ellipsis = "\u{2026}";
    if kit.text_width(ellipsis, size_pt, weight) > max_w {
        return String::new();
    }
    let mut end = 0;
    for (idx, ch) in title.char_indices() {
        let next = idx + ch.len_utf8();
        let candidate = format!("{}{}", &title[..next], ellipsis);
        if kit.text_width(&candidate, size_pt, weight) > max_w {
            break;
        }
        end = next;
    }
    format!("{}{}", &title[..end], ellipsis)
}
