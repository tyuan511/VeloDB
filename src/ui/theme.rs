use gpui::{hsla, point, px, rgb, transparent_black, BoxShadow, Hsla, Pixels, Rgba};

/// Native macOS Liquid Glass theme tokens modeled on Portus's Graphite (dark)
/// and Paper (light) palettes with continuous translucency & legibility curves.
#[derive(Clone, Copy, Debug)]
pub struct VeloTheme {
    pub is_dark: bool,
    pub font_size: f32,
    pub opacity: u8,
    pub window_bg: Hsla,
    pub content_bg: Hsla,
    pub chrome_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub titlebar_bg: Hsla,
    pub panel_bg: Hsla,
    pub surface_1: Hsla,
    pub surface_2: Hsla,
    pub surface_3: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text_1: Hsla,
    pub text_2: Hsla,
    pub text_3: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub green: Hsla,
    pub green_soft: Hsla,
    pub amber: Hsla,
    pub amber_soft: Hsla,
    pub red: Hsla,
    pub red_soft: Hsla,
    pub purple: Hsla,
    pub purple_soft: Hsla,
    pub cyan: Hsla,
    pub cyan_soft: Hsla,
    pub row_hover: Hsla,
    pub row_selected: Hsla,
    pub zebra_row: Hsla,
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(hex: u32) -> f32 {
    let r = srgb_to_linear(((hex >> 16) & 0xff) as f32 / 255.0);
    let g = srgb_to_linear(((hex >> 8) & 0xff) as f32 / 255.0);
    let b = srgb_to_linear((hex & 0xff) as f32 / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn mix_rgb(base: u32, target: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let blend = |shift: u32| -> u32 {
        let a = ((base >> shift) & 0xff) as f32;
        let b = ((target >> shift) & 0xff) as f32;
        (a + (b - a) * t).round().clamp(0.0, 255.0) as u32
    };
    (blend(16) << 16) | (blend(8) << 8) | blend(0)
}

fn translucency_factor(opacity: u8) -> f32 {
    f32::from(100u8.saturating_sub(opacity.clamp(50, 100))) / 50.0
}

fn lift_dark_text(hex: u32, translucency: f32, target_luminance: f32) -> u32 {
    if translucency <= 0.0 {
        return hex;
    }
    const CRISP_WHITE: u32 = 0xf8fafc;
    let cur = relative_luminance(hex);
    let amount = if cur >= target_luminance {
        0.10 * translucency
    } else {
        let needed = ((target_luminance - cur) / (0.94 - cur).max(0.01)).clamp(0.0, 1.0);
        (needed.powf(0.75) * translucency)
            .max(0.14 * translucency)
            .min(0.72)
    };
    mix_rgb(hex, CRISP_WHITE, amount)
}

fn rgb_alpha(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = rgb(hex).into();
    c.a = alpha;
    c
}

impl VeloTheme {
    pub fn from_mode(
        is_dark: bool,
        vibrancy: bool,
        conn_accent_hex: Option<&str>,
        font_size: f32,
    ) -> Self {
        Self::from_settings_mode(
            is_dark,
            vibrancy,
            crate::config::DEFAULT_WINDOW_OPACITY,
            conn_accent_hex,
            font_size,
        )
    }

    pub fn from_settings_mode(
        is_dark: bool,
        vibrancy: bool,
        window_opacity: u8,
        conn_accent_hex: Option<&str>,
        font_size: f32,
    ) -> Self {
        let base_fs = font_size.clamp(11.0, 16.0);
        let eff_opacity = if vibrancy {
            window_opacity.clamp(50, 100)
        } else {
            100
        };
        let is_glass = eff_opacity < 100;

        let mut t = if is_dark {
            // Portus Graphite dark palette — crisp neutral macOS dark glass
            const BG: u32 = 0x151619;
            const PANEL: u32 = 0x1c1d21;
            const CHROME: u32 = 0x1e1f23;

            let tl = translucency_factor(eff_opacity);
            let fg1 = if is_glass {
                lift_dark_text(0xebebef, tl, 0.80)
            } else {
                0xebebef
            };
            let fg2 = if is_glass {
                lift_dark_text(0x9c9ea6, tl, 0.56)
            } else {
                0x9c9ea6
            };
            let fg3 = if is_glass {
                lift_dark_text(0x6e717c, tl, 0.38)
            } else {
                0x6e717c
            };

            let island_a = if is_glass {
                let s = f32::from(eff_opacity.clamp(50, 100) - 50) / 50.0;
                0.60 + s * (1.0 - 0.60)
            } else {
                1.0
            };
            let content_a = if is_glass {
                let s = f32::from(eff_opacity.clamp(50, 100) - 50) / 50.0;
                0.66 + s * (1.0 - 0.66)
            } else {
                1.0
            };
            let header_a = if is_glass { 0.94 } else { 1.0 };
            let panel_a = if is_glass { 0.93 } else { 1.0 };

            Self {
                is_dark: true,
                font_size: base_fs,
                opacity: eff_opacity,
                // Unified translucent base canvas for titlebar, shell gutters, and launcher
                window_bg: rgb_alpha(BG, content_a),
                content_bg: rgb_alpha(BG, content_a),
                chrome_bg: rgb_alpha(CHROME, content_a),
                sidebar_bg: rgb_alpha(PANEL, island_a),
                titlebar_bg: rgb_alpha(PANEL, header_a),
                panel_bg: rgb_alpha(PANEL, panel_a),
                surface_1: hsla(0.0, 0.0, 1.0, 0.045),
                surface_2: hsla(0.0, 0.0, 1.0, 0.08),
                surface_3: hsla(0.0, 0.0, 1.0, 0.13),
                border: hsla(0.0, 0.0, 1.0, 0.08),
                border_strong: hsla(0.0, 0.0, 1.0, 0.145),
                text_1: rgb(fg1).into(),
                text_2: rgb(fg2).into(),
                text_3: rgb(fg3).into(),
                accent: rgb(0x0a84ff).into(),
                accent_soft: rgb_alpha(0x0a84ff, 0.17),
                green: rgb(0x30d158).into(),
                green_soft: rgb_alpha(0x30d158, 0.16),
                amber: rgb(0xff9f0a).into(),
                amber_soft: rgb_alpha(0xff9f0a, 0.16),
                red: rgb(0xff453a).into(),
                red_soft: rgb_alpha(0xff453a, 0.15),
                purple: rgb(0xbf5af2).into(),
                purple_soft: rgb_alpha(0xbf5af2, 0.16),
                cyan: rgb(0x64d2ff).into(),
                cyan_soft: rgb_alpha(0x64d2ff, 0.15),
                row_hover: hsla(0.0, 0.0, 1.0, 0.045),
                row_selected: rgb_alpha(0x0a84ff, 0.16),
                zebra_row: hsla(0.0, 0.0, 1.0, 0.018),
            }
        } else {
            // Portus Paper light palette — luminous frosted macOS glass that stays
            // bright and legible even when a dark window sits behind part of it.
            const BG: u32 = 0xffffff;
            const PANEL: u32 = 0xf4f5f8;
            const CHROME: u32 = 0xf7f8fb;

            let island_a = if is_glass {
                let s = f32::from(eff_opacity.clamp(50, 100) - 50) / 50.0;
                0.62 + s * (1.0 - 0.62)
            } else {
                1.0
            };
            let content_a = if is_glass {
                let s = f32::from(eff_opacity.clamp(50, 100) - 50) / 50.0;
                0.68 + s * (1.0 - 0.68)
            } else {
                1.0
            };
            let header_a = if is_glass { 0.96 } else { 1.0 };
            let panel_a = if is_glass { 0.95 } else { 1.0 };

            Self {
                is_dark: false,
                font_size: base_fs,
                opacity: eff_opacity,
                window_bg: rgb_alpha(CHROME, content_a),
                content_bg: rgb_alpha(CHROME, content_a),
                chrome_bg: rgb_alpha(CHROME, content_a),
                sidebar_bg: rgb_alpha(PANEL, island_a),
                titlebar_bg: rgb_alpha(PANEL, header_a),
                panel_bg: rgb_alpha(BG, panel_a),
                surface_1: hsla(0.0, 0.0, 0.0, 0.032),
                surface_2: hsla(0.0, 0.0, 0.0, 0.058),
                surface_3: hsla(0.0, 0.0, 0.0, 0.095),
                border: hsla(0.0, 0.0, 0.0, 0.085),
                border_strong: hsla(0.0, 0.0, 0.0, 0.14),
                text_1: rgb(0x1d1f24).into(),
                text_2: rgb(0x4b505c).into(),
                text_3: rgb(0x767c8a).into(),
                accent: rgb(0x007aff).into(),
                accent_soft: rgb_alpha(0x007aff, 0.12),
                green: rgb(0x248a3d).into(),
                green_soft: rgb_alpha(0x248a3d, 0.12),
                amber: rgb(0xb25000).into(),
                amber_soft: rgb_alpha(0xb25000, 0.12),
                red: rgb(0xd70015).into(),
                red_soft: rgb_alpha(0xd70015, 0.10),
                purple: rgb(0x8944ab).into(),
                purple_soft: rgb_alpha(0x8944ab, 0.11),
                cyan: rgb(0x0071a4).into(),
                cyan_soft: rgb_alpha(0x0071a4, 0.11),
                row_hover: hsla(0.0, 0.0, 0.0, 0.032),
                row_selected: rgb_alpha(0x007aff, 0.11),
                zebra_row: hsla(0.0, 0.0, 0.0, 0.018),
            }
        };

        if let Some(hex) = conn_accent_hex {
            if let Some(c) = parse_hex(hex) {
                t.accent = c;
                t.accent_soft = with_alpha(c, if is_dark { 0.17 } else { 0.11 });
                t.row_selected = with_alpha(c, if is_dark { 0.16 } else { 0.10 });
            }
        }
        t
    }

    pub fn is_glass(&self) -> bool {
        self.opacity < 100
    }

    /// Root window backdrop: transparent when Liquid Glass is active so each
    /// region paints a single clean translucent layer over the native Gaussian
    /// blur without muddy double-stacking.
    pub fn root_bg(&self) -> Hsla {
        if self.is_glass() {
            transparent_black()
        } else {
            self.window_bg
        }
    }

    /// Floating Liquid Glass island surface layered over `content_bg` / `chrome_bg`
    /// (sidebar, launcher rail, settings nav). Uses a bright frosted wash in
    /// light mode so dark windows behind the sidebar never turn it muddy gray.
    pub fn glass_island_bg(&self) -> Hsla {
        if self.is_dark {
            if self.is_glass() {
                hsla(0.0, 0.0, 1.0, 0.055)
            } else {
                rgb(0x1c1d21).into()
            }
        } else if self.is_glass() {
            hsla(0.0, 0.0, 1.0, 0.56)
        } else {
            rgb(0xf4f5f8).into()
        }
    }

    /// Workspace main data/SQL card surface layered inside `chrome_bg`.
    pub fn workspace_card_bg(&self) -> Hsla {
        if self.is_dark {
            if self.is_glass() {
                hsla(222.0 / 360.0, 0.16, 0.08, 0.34)
            } else {
                rgb(0x141518).into()
            }
        } else if self.is_glass() {
            hsla(0.0, 0.0, 1.0, 0.62)
        } else {
            rgb(0xffffff).into()
        }
    }

    /// Translucent glass capsule container (titlebar pill groups, tab rail, segmented controls).
    pub fn glass_capsule_bg(&self) -> Hsla {
        if self.is_dark {
            hsla(0.0, 0.0, 1.0, 0.07)
        } else {
            hsla(0.0, 0.0, 1.0, 0.62)
        }
    }

    /// Hover fill inside a glass capsule or floating island.
    pub fn glass_hover_pill(&self) -> Hsla {
        if self.is_dark {
            hsla(0.0, 0.0, 1.0, 0.115)
        } else {
            hsla(0.0, 0.0, 1.0, 0.80)
        }
    }

    /// Active/selected pill fill inside a glass capsule or floating island.
    pub fn glass_active_pill(&self) -> Hsla {
        if self.is_dark {
            hsla(0.0, 0.0, 1.0, 0.16)
        } else {
            hsla(0.0, 0.0, 1.0, 0.95)
        }
    }

    /// Subtle specular glass rim border.
    pub fn glass_rim(&self) -> Hsla {
        if self.is_dark {
            hsla(0.0, 0.0, 1.0, 0.13)
        } else {
            hsla(0.0, 0.0, 0.0, 0.075)
        }
    }

    /// Stronger specular rim for active pills, popovers, and modal cards.
    pub fn glass_rim_strong(&self) -> Hsla {
        if self.is_dark {
            hsla(0.0, 0.0, 1.0, 0.22)
        } else {
            hsla(0.0, 0.0, 0.0, 0.12)
        }
    }

    /// Translucent glass card surface (connection cards, feature cards, inset settings cards).
    pub fn glass_card_bg(&self) -> Hsla {
        if self.is_dark {
            if self.is_glass() {
                hsla(0.0, 0.0, 1.0, 0.055)
            } else {
                rgb(0x1f2025).into()
            }
        } else if self.is_glass() {
            hsla(0.0, 0.0, 1.0, 0.78)
        } else {
            rgb(0xffffff).into()
        }
    }

    pub fn glass_card_hover_bg(&self) -> Hsla {
        if self.is_dark {
            if self.is_glass() {
                hsla(0.0, 0.0, 1.0, 0.09)
            } else {
                rgb(0x272930).into()
            }
        } else if self.is_glass() {
            hsla(0.0, 0.0, 1.0, 0.92)
        } else {
            rgb(0xf8f9fb).into()
        }
    }

    /// Frosted elevated background for popovers, context menus, command palette, and modals.
    pub fn popover_bg(&self) -> Hsla {
        self.panel_bg
    }

    /// Translucent settings modal canvas that tracks `window_opacity` live so
    /// dragging the opacity slider previews Liquid Glass depth in real time.
    pub fn settings_canvas_bg(&self) -> Hsla {
        if !self.is_glass() {
            return self.panel_bg;
        }
        let s = f32::from(self.opacity.clamp(50, 100) - 50) / 50.0;
        if self.is_dark {
            let a = 0.68 + s * (1.0 - 0.68);
            rgb_alpha(0x18191d, a)
        } else {
            let a = 0.48 + s * (1.0 - 0.48);
            rgb_alpha(0xffffff, a)
        }
    }

    /// Dimming scrim behind centered modals & command palette.
    pub fn overlay_backdrop(&self) -> Hsla {
        if self.is_glass() {
            hsla(0.0, 0.0, 0.0, if self.is_dark { 0.32 } else { 0.14 })
        } else {
            hsla(0.0, 0.0, 0.0, if self.is_dark { 0.54 } else { 0.26 })
        }
    }

    /// Ultra-fine hairline separator.
    pub fn hairline(&self) -> Hsla {
        self.border
    }

    /// Emphasized hairline separator.
    pub fn hairline_strong(&self) -> Hsla {
        self.border_strong
    }

    /// Soft elevation shadow for floating sidebar islands over the frosted window plane.
    pub fn island_shadow(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.22 } else { 0.055 }),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(16.0),
                spread_radius: px(-2.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.14 } else { 0.03 }),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    }

    /// Subtle macOS glass elevation shadow for floating popovers and menus.
    pub fn glass_shadow(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.34 } else { 0.09 }),
                offset: point(px(0.0), px(8.0)),
                blur_radius: px(24.0),
                spread_radius: px(-4.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.20 } else { 0.05 }),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]
    }

    /// Deeper two-tier elevation shadow for modal dialogs and command palette.
    pub fn modal_shadow(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.56 } else { 0.20 }),
                offset: point(px(0.0), px(22.0)),
                blur_radius: px(56.0),
                spread_radius: px(-8.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, if self.is_dark { 0.32 } else { 0.08 }),
                offset: point(px(0.0), px(6.0)),
                blur_radius: px(16.0),
                spread_radius: px(-2.0),
                inset: false,
            },
        ]
    }

    /// Micro labels: badges, data-type pills, keyboard hints, sidebar group headers.
    pub fn fs_xs(&self) -> Pixels {
        px((self.font_size - 2.0).max(9.5))
    }

    /// Secondary UI text: status bar, segmented tabs, metadata, row numbers, form labels.
    pub fn fs_sm(&self) -> Pixels {
        px((self.font_size - 1.0).max(10.5))
    }

    /// Primary UI & data text: sidebar items, search/form inputs, grid cells, buttons, editors.
    pub fn fs_md(&self) -> Pixels {
        px(self.font_size)
    }

    /// Section & modal titles.
    pub fn fs_lg(&self) -> Pixels {
        px(self.font_size + 1.5)
    }

    /// Page headings.
    pub fn fs_xl(&self) -> Pixels {
        px(self.font_size + 3.0)
    }

    /// Hero titles & large KPI numbers.
    pub fn fs_2xl(&self) -> Pixels {
        px(self.font_size + 8.0)
    }

    /// Extra vertical breathing room added when global font size exceeds 12px.
    fn scale_extra(&self) -> f32 {
        (self.font_size - 12.0).max(0.0)
    }

    /// Standard single-line control height (buttons, inputs, tabs, sidebar rows).
    pub fn control_h(&self) -> Pixels {
        px(28.0 + self.scale_extra() * 1.5)
    }

    /// Data grid header height.
    pub fn table_header_h(&self) -> Pixels {
        px(32.0 + self.scale_extra() * 1.5)
    }

    /// Data grid row height adjusted by row density and global font size.
    pub fn table_row_h(&self, density: &str) -> Pixels {
        let base = match density {
            "compact" => 28.0,
            "spacious" => 38.0,
            _ => 32.0,
        };
        px(base + self.scale_extra() * 1.5)
    }

    /// SQL result grid row & header height.
    pub fn sql_row_h(&self) -> Pixels {
        px(30.0 + self.scale_extra() * 1.5)
    }

    /// Solid emerald fill suitable for primary green action buttons with white text.
    pub fn green_solid(&self) -> Hsla {
        if self.is_dark {
            rgb(0x28b84c).into()
        } else {
            self.green
        }
    }
}

pub fn parse_hex(hex: &str) -> Option<Hsla> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    let rgba = Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    };
    Some(rgba.into())
}

pub fn with_alpha(mut c: Hsla, alpha: f32) -> Hsla {
    c.a = alpha;
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hsla_to_hex(c: Hsla) -> u32 {
        let rgba: Rgba = c.into();
        let r = (rgba.r * 255.0).round().clamp(0.0, 255.0) as u32;
        let g = (rgba.g * 255.0).round().clamp(0.0, 255.0) as u32;
        let b = (rgba.b * 255.0).round().clamp(0.0, 255.0) as u32;
        (r << 16) | (g << 8) | b
    }

    fn contrast_ratio(a: u32, b: u32) -> f32 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn glass_and_opaque_modes_behave_smoothly() {
        let dark_opaque = VeloTheme::from_settings_mode(true, false, 84, None, 13.0);
        assert!(!dark_opaque.is_glass());
        assert_eq!(dark_opaque.opacity, 100);
        assert!((dark_opaque.content_bg.a - 1.0).abs() < f32::EPSILON);
        assert!((dark_opaque.root_bg().a - 1.0).abs() < f32::EPSILON);

        let dark_glass = VeloTheme::from_settings_mode(true, true, 84, None, 13.0);
        assert!(dark_glass.is_glass());
        assert_eq!(dark_glass.opacity, 84);
        assert!(dark_glass.root_bg().a == 0.0);
        assert!(dark_glass.sidebar_bg.a < dark_glass.content_bg.a);
        assert!(dark_glass.content_bg.a < 1.0);
        assert!(dark_glass.glass_island_bg().a < 0.2);

        let light_glass = VeloTheme::from_settings_mode(false, true, 84, None, 13.0);
        assert!(light_glass.is_glass());
        assert!(light_glass.root_bg().a == 0.0);
        assert!(light_glass.sidebar_bg.a < light_glass.content_bg.a);
        assert!(light_glass.content_bg.a < 1.0);
        assert!(light_glass.glass_island_bg().a > 0.4);
    }

    #[test]
    fn dark_glass_text_remains_legible_at_min_opacity_over_bright_backdrop() {
        let bright_hud_backdrop = mix_rgb(0xffffff, 0x282828, 0.40);
        let theme = VeloTheme::from_settings_mode(true, true, 50, None, 13.0);

        let eff_content = mix_rgb(
            bright_hud_backdrop,
            hsla_to_hex(theme.content_bg),
            theme.content_bg.a,
        );
        let eff_island = mix_rgb(
            bright_hud_backdrop,
            hsla_to_hex(theme.sidebar_bg),
            theme.sidebar_bg.a,
        );

        assert!(contrast_ratio(hsla_to_hex(theme.text_1), eff_content) >= 6.0);
        assert!(contrast_ratio(hsla_to_hex(theme.text_2), eff_content) >= 4.5);
        assert!(contrast_ratio(hsla_to_hex(theme.text_3), eff_content) >= 3.0);
        assert!(contrast_ratio(hsla_to_hex(theme.text_2), eff_island) >= 3.5);
    }

    #[test]
    fn light_glass_remains_luminous_over_dark_backdrop() {
        let dark_window_behind = 0x18191d;
        let theme = VeloTheme::from_settings_mode(false, true, 70, None, 13.0);
        let eff_base = mix_rgb(
            dark_window_behind,
            hsla_to_hex(theme.content_bg),
            theme.content_bg.a,
        );
        let eff_island = mix_rgb(
            eff_base,
            hsla_to_hex(theme.glass_island_bg()),
            theme.glass_island_bg().a,
        );

        assert!(relative_luminance(eff_base) >= 0.55);
        assert!(relative_luminance(eff_island) >= 0.72);
        assert!(contrast_ratio(hsla_to_hex(theme.text_1), eff_island) >= 9.0);
        assert!(contrast_ratio(hsla_to_hex(theme.text_2), eff_island) >= 4.5);
    }
}
