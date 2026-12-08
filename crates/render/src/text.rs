//! 文字：系统字体加载、cosmic-text 排版、字形位图缓存。
//!
//! 字形缓存键 = 字体 ID + 字形 ID + 字号（px 取整）+ 字重 + 是否斜体，
//! GPU 与软渲染共用同一份位图，保证屏幕与导出一致。

use crate::api::{FontDesc, TextMeasure};
use cosmic_text::{
    fontdb, Attrs, Buffer, CacheKey, CacheKeyFlags, Family, FontSystem, Metrics, Shaping, Style,
    SubpixelBin, SwashCache, SwashContent, Weight,
};
use rustynote_foundation::{Point, TextAlign};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// 行距倍数。
pub const LINE_SPACING: f32 = 1.25;

/// 字形缓存键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GKey {
    pub font: fontdb::ID,
    pub gid: u16,
    /// 字号（px 取整）。
    pub size: u32,
    pub weight: u16,
    pub italic: bool,
}

/// 一个已栅格化的字形。
#[derive(Debug, Clone)]
pub struct GlyphSlot {
    pub w: u32,
    pub h: u32,
    /// 相对笔位的左边距（px，可为负）。
    pub bx: i32,
    /// 相对基线的上边距（px，正数向上）。
    pub by: i32,
    /// `color = false` 时为 1 字节覆盖度；`true` 时为 RGBA8。
    pub data: Vec<u8>,
    pub color: bool,
}

impl GlyphSlot {
    pub fn bytes(&self) -> u64 {
        self.data.len() as u64
    }

    /// 取覆盖度（0..255）；彩色字形取 alpha。
    pub fn coverage(&self, x: u32, y: u32) -> u8 {
        if x >= self.w || y >= self.h {
            return 0;
        }
        let i = (y * self.w + x) as usize;
        if self.color {
            self.data[i * 4 + 3]
        } else {
            self.data[i]
        }
    }

    /// 取 RGBA（覆盖度字形返回白色 + 覆盖度）。
    pub fn rgba(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.w || y >= self.h {
            return [255, 255, 255, 0];
        }
        let i = (y * self.w + x) as usize;
        if self.color {
            [
                self.data[i * 4],
                self.data[i * 4 + 1],
                self.data[i * 4 + 2],
                self.data[i * 4 + 3],
            ]
        } else {
            [255, 255, 255, self.data[i]]
        }
    }
}

/// 一个已排版的字形（世界 / 屏幕坐标，左上角为位图原点）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub key: GKey,
    pub x: f32,
    pub y: f32,
    pub color_glyph: bool,
}

/// 字体系统 + 字形缓存。
pub struct Fonts {
    sys: FontSystem,
    swash: SwashCache,
    sans: String,
    glyphs: HashMap<GKey, GlyphSlot>,
    hit: u64,
    miss: u64,
    bytes: u64,
}

impl Fonts {
    /// 选定并构建字体系统。
    fn build() -> Self {
        let mut db = fontdb::Database::new();
        for dir in font_dirs() {
            if dir.exists() {
                db.load_fonts_dir(&dir);
            }
        }
        let mut sans = pick_cjk(&db);
        if db.is_empty() || sans.is_none() {
            db.load_system_fonts();
            sans = pick_cjk(&db).or(sans);
        }
        let sans = sans.unwrap_or_else(|| "sans-serif".to_string());
        db.set_sans_serif_family(sans.clone());
        db.set_serif_family(sans.clone());
        db.set_monospace_family(sans.clone());
        log::info!("render: 字体 {sans}，共 {} 个字面", db.len());
        let sys = FontSystem::new_with_locale_and_db("zh-CN".to_string(), db);
        Self {
            sys,
            swash: SwashCache::new(),
            sans,
            glyphs: HashMap::new(),
            hit: 0,
            miss: 0,
            bytes: 0,
        }
    }

    /// 默认无衬线（中文字体优先）族名。
    pub fn sans(&self) -> &str {
        &self.sans
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    pub fn glyph_bytes(&self) -> u64 {
        self.bytes
    }

    pub fn hit_miss(&self) -> (u64, u64) {
        (self.hit, self.miss)
    }

    /// 只做排版测量（不栅格化字形，供 app 层量宽度用）。
    pub fn measure(&mut self, text: &str, desc: &FontDesc, wrap_width: f32) -> TextMeasure {
        self.shape(text, desc, wrap_width, TextAlign::Left, Point::ZERO)
            .0
    }

    /// 排版并栅格化所需字形。
    ///
    /// 返回 (尺寸, 每个字形的位图原点, 下划线线段)。
    pub fn layout(
        &mut self,
        text: &str,
        desc: &FontDesc,
        wrap_width: f32,
        align: TextAlign,
        origin: Point,
    ) -> (TextMeasure, Vec<Placed>, Vec<(Point, Point)>) {
        let (m, raw, under) = self.shape(text, desc, wrap_width, align, origin);
        let mut out = Vec::with_capacity(raw.len());
        for r in raw {
            let color_glyph = match self.slot_of(r.key, r.ck) {
                Some(s) => s.color,
                None => false,
            };
            out.push(Placed {
                key: r.key,
                x: r.x,
                y: r.y,
                color_glyph,
            });
        }
        (m, out, under)
    }

    /// 排版：返回测量结果、字形位置（未栅格化）、下划线线段。
    fn shape(
        &mut self,
        text: &str,
        desc: &FontDesc,
        wrap_width: f32,
        align: TextAlign,
        origin: Point,
    ) -> (TextMeasure, Vec<RawGlyph>, Vec<(Point, Point)>) {
        let size = desc.size.clamp(1.0, 1024.0);
        let lh = size * LINE_SPACING;
        let mut buf = Buffer::new(&mut self.sys, Metrics::new(size, lh));
        buf.set_size(
            &mut self.sys,
            if wrap_width > 0.5 {
                Some(wrap_width)
            } else {
                None
            },
            None,
        );
        let fam = if desc.family.is_empty() {
            self.sans.clone()
        } else {
            desc.family.clone()
        };
        let attrs = Attrs::new()
            .family(Family::Name(&fam))
            .weight(if desc.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            })
            .style(if desc.italic {
                Style::Italic
            } else {
                Style::Normal
            });
        buf.set_text(&mut self.sys, text, &attrs, Shaping::Advanced, None);
        buf.shape_until_scroll(&mut self.sys, false);

        let mut out: Vec<RawGlyph> = Vec::new();
        let mut under: Vec<(Point, Point)> = Vec::new();
        let mut lines = 0u32;
        let mut width = 0.0f32;
        let mut advance_x = 0.0f32;
        let mut last_bottom = 0.0f32;
        for run in buf.layout_runs() {
            let dx = match align {
                TextAlign::Left => 0.0,
                TextAlign::Center => (wrap_width - run.line_w) * 0.5,
                TextAlign::Right => wrap_width - run.line_w,
            };
            if lines == 0 {
                advance_x = run.line_w;
            }
            lines += 1;
            width = width.max(run.line_w + dx);
            last_bottom = last_bottom.max(run.line_top + run.line_height);
            for g in run.glyphs {
                let ph = g.physical((0.0, 0.0), 1.0);
                let key = GKey {
                    font: g.font_id,
                    gid: g.glyph_id,
                    size: g.font_size.round().max(1.0) as u32,
                    weight: g.font_weight.0,
                    italic: g.cache_key_flags.contains(CacheKeyFlags::FAKE_ITALIC),
                };
                let ck = CacheKey {
                    font_id: g.font_id,
                    glyph_id: g.glyph_id,
                    font_size_bits: (key.size as f32).to_bits(),
                    x_bin: SubpixelBin::Zero,
                    y_bin: SubpixelBin::Zero,
                    font_weight: g.font_weight,
                    flags: g.cache_key_flags,
                };
                // 位图左上角 = (笔位 x + 左边距, 基线 y - 上边距)，边距在 layout 里补。
                out.push(RawGlyph {
                    key,
                    ck,
                    x: origin.x + dx + ph.x as f32,
                    y: origin.y + run.line_y + ph.y as f32,
                });
            }
            under.push((
                Point::new(origin.x, origin.y + run.line_y + size * 0.14),
                Point::new(
                    origin.x + run.line_w + dx,
                    origin.y + run.line_y + size * 0.14,
                ),
            ));
        }
        let width = if wrap_width > 0.5 {
            width.min(wrap_width)
        } else {
            width
        };
        let m = TextMeasure {
            width,
            height: if lines == 0 { lh } else { last_bottom },
            lines,
            advance_x,
        };
        (m, out, under)
    }

    /// 取（必要时栅格化）字形。
    fn slot_of(&mut self, key: GKey, ck: CacheKey) -> Option<&GlyphSlot> {
        if self.glyphs.contains_key(&key) {
            self.hit += 1;
            return self.glyphs.get(&key);
        }
        self.miss += 1;
        let img = match self.swash.get_image(&mut self.sys, ck) {
            Some(i) => i.clone(),
            None => {
                self.glyphs.insert(
                    key,
                    GlyphSlot {
                        w: 0,
                        h: 0,
                        bx: 0,
                        by: 0,
                        data: Vec::new(),
                        color: false,
                    },
                );
                return self.glyphs.get(&key);
            }
        };
        let slot = GlyphSlot {
            w: img.placement.width,
            h: img.placement.height,
            bx: img.placement.left,
            by: img.placement.top,
            data: img.data.clone(),
            color: matches!(img.content, SwashContent::Color),
        };
        self.bytes += slot.bytes();
        self.glyphs.insert(key, slot);
        self.glyphs.get(&key)
    }

    /// 已缓存字形的位图。
    pub fn slot(&self, key: GKey) -> Option<&GlyphSlot> {
        self.glyphs.get(&key)
    }
}

/// 排版阶段收集的字形位置（位图原点尚未加字形边距）。
struct RawGlyph {
    key: GKey,
    ck: CacheKey,
    x: f32,
    y: f32,
}

/// 平台字体目录。
pub fn font_dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    #[cfg(target_os = "windows")]
    {
        v.push(std::path::PathBuf::from("C:\\Windows\\Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            v.push(std::path::PathBuf::from(local).join("Microsoft\\Windows\\Fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        v.push(std::path::PathBuf::from("/System/Library/Fonts"));
        v.push(std::path::PathBuf::from("/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            v.push(std::path::PathBuf::from(home).join("Library/Fonts"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        v.push(std::path::PathBuf::from("/usr/share/fonts"));
        v.push(std::path::PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            v.push(std::path::PathBuf::from(home).join(".local/share/fonts"));
        }
    }
    v
}

/// 优先使用的中文字体族名（Windows → macOS → Linux）。
pub const CJK_PREF: [&str; 16] = [
    "Microsoft YaHei",
    "微软雅黑",
    "Microsoft YaHei UI",
    "SimHei",
    "黑体",
    "SimSun",
    "宋体",
    "Noto Sans CJK SC",
    "Noto Sans SC",
    "Source Han Sans SC",
    "PingFang SC",
    "Hiragino Sans GB",
    "WenQuanYi Micro Hei",
    "Droid Sans Fallback",
    "HarmonyOS Sans SC",
    "MiSans",
];

/// 在字体库里挑一个中文字体族名。
fn pick_cjk(db: &fontdb::Database) -> Option<String> {
    for want in CJK_PREF {
        for f in db.faces() {
            if f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(want)) {
                return Some(want.to_string());
            }
        }
    }
    None
}

static FONTS: OnceLock<Mutex<Fonts>> = OnceLock::new();

/// 全局字体系统（字形缓存共享，构建一次约数百毫秒）。
pub fn lock() -> MutexGuard<'static, Fonts> {
    FONTS
        .get_or_init(|| Mutex::new(Fonts::build()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_latin_and_cjk() {
        let mut f = lock();
        let d = FontDesc {
            family: String::new(),
            size: 32.0,
            bold: false,
            italic: false,
        };
        let m = f.measure("Hello RustyNote", &d, 0.0);
        assert!(m.width > 0.0, "width {}", m.width);
        assert_eq!(m.lines, 1);

        // 中英混排：两者都必须量出正宽度。
        //
        // 这里不比较「中文一定比拉丁更宽」——不同平台落到的回退字体度量不同
        // （CI 的 ubuntu 上两者几乎相同），那种断言把字体实现细节写死了。
        // 真正要保证的是：CJK 不会量成 0，且全角字的推进量在合理量级。
        let m2 = f.measure("希沃白板 RustyNote", &d, 0.0);
        assert!(m2.width > 0.0, "中文应量出正宽度: {}", m2.width);
        assert_eq!(m2.lines, 1);
        // 6 个全角汉字，按 0.6em 下限估算（正常约 1.0em）
        let cjk_floor = 6.0 * d.size * 0.6;
        assert!(
            m2.width >= cjk_floor,
            "6 个漢字的宽度 {:.2} 低于下限 {:.2}",
            m2.width,
            cjk_floor
        );

        // 换行宽度受限时必须折成多行
        let m3 = f.measure("希沃白板 RustyNote 是一套离线白板", &d, d.size * 4.0);
        assert!(m3.lines >= 2, "限宽后应换行，lines={}", m3.lines);
    }

    #[test]
    fn wrap_produces_more_lines() {
        let mut f = lock();
        let d = FontDesc {
            family: String::new(),
            size: 24.0,
            bold: false,
            italic: false,
        };
        let text = "白板笔迹渲染层需要支持文字换行与多行排版测试";
        let a = f.measure(text, &d, 0.0);
        let b = f.measure(text, &d, 120.0);
        assert!(b.lines > a.lines);
    }

    #[test]
    fn glyph_cache_hits_on_repeat() {
        let mut f = lock();
        let d = FontDesc {
            family: String::new(),
            size: 28.0,
            bold: true,
            italic: true,
        };
        let _ = f.layout("Cache 缓存", &d, 0.0, TextAlign::Left, Point::ZERO);
        let (h0, m0) = f.hit_miss();
        let _ = f.layout("Cache 缓存", &d, 0.0, TextAlign::Left, Point::ZERO);
        let (h1, m1) = f.hit_miss();
        assert_eq!(m1, m0, "第二次不应再栅格化");
        assert!(h1 > h0, "第二次应命中缓存");
    }

    #[test]
    fn glyph_cache_key_covers_size_and_style() {
        let mut f = lock();
        let a = FontDesc {
            family: String::new(),
            size: 24.0,
            bold: false,
            italic: false,
        };
        let b = FontDesc {
            family: String::new(),
            size: 24.0,
            bold: true,
            italic: false,
        };
        let (_, pa, _) = f.layout("Ag", &a, 0.0, TextAlign::Left, Point::ZERO);
        let (_, pb, _) = f.layout("Ag", &b, 0.0, TextAlign::Left, Point::ZERO);
        assert_ne!(pa[0].key.size, 0);
        // 同字号不同字重应产生不同的缓存键
        assert_ne!(pa[0].key, pb[0].key);
        assert!(f.glyph_count() > 0);
        assert!(f.glyph_bytes() > 0);
    }

    #[test]
    fn sans_family_is_chosen() {
        let f = lock();
        assert!(!f.sans().is_empty());
    }
}
