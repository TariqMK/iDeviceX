// Writes PDF files offline with krilla: chats as bubbles and notes as pages of text.
// Text is laid out here: font fallback (bundled Noto Sans and Noto Sans Arabic first, then
// the computer's own fonts for scripts and emoji they lack), right-to-left text with the
// Unicode bidi algorithm, shaping with rustybuzz, and line breaking.

use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{Path as KPath, PathBuilder, Point, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph};
use rustybuzz::ttf_parser;
use std::collections::HashMap;
use std::sync::Arc;
use unicode_bidi::BidiInfo;

static REGULAR: &[u8] = include_bytes!("../fonts/NotoSans-Regular.ttf");
static BOLD: &[u8] = include_bytes!("../fonts/NotoSans-Bold.ttf");
static ARABIC: &[u8] = include_bytes!("../fonts/NotoSansArabic-Regular.ttf");

/// A4 in points, with margins.
const PAGE_W: f32 = 595.0;
const PAGE_H: f32 = 842.0;
const MARGIN: f32 = 48.0;
const BOTTOM: f32 = PAGE_H - 60.0;
const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN;

pub type Rgb = (u8, u8, u8);
const INK: Rgb = (23, 23, 23);
const MUTED: Rgb = (115, 115, 115);
const ME_BG: Rgb = (15, 118, 110);
const ME_INK: Rgb = (255, 255, 255);
const THEM_BG: Rgb = (233, 233, 235);

// ---------- Fonts ----------

enum Bytes {
    Static(&'static [u8]),
    Owned(Arc<Vec<u8>>),
}

impl Bytes {
    fn get(&self) -> &[u8] {
        match self {
            Bytes::Static(b) => b,
            Bytes::Owned(b) => b,
        }
    }
}

struct FaceData {
    bytes: Bytes,
    index: u32,
    font: Font,
    /// Parsed once for bundled fonts; system fonts are parsed when used.
    rb: Option<rustybuzz::Face<'static>>,
}

/// The fonts of one export. Bundled fonts first; the computer's fonts load only when needed.
pub struct Fonts {
    faces: Vec<FaceData>,
    /// Font chosen for a character, for regular and bold text.
    chosen: HashMap<(char, bool), usize>,
    system: Option<fontdb::Database>,
    loaded: HashMap<fontdb::ID, usize>,
}

const F_REGULAR: usize = 0;
const F_BOLD: usize = 1;
const F_ARABIC: usize = 2;

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
    pub fn new() -> Fonts {
        let face = |b: &'static [u8]| FaceData {
            bytes: Bytes::Static(b),
            index: 0,
            font: Font::new(b.into(), 0).expect("bundled font"),
            rb: rustybuzz::Face::from_slice(b, 0),
        };
        Fonts {
            faces: vec![face(REGULAR), face(BOLD), face(ARABIC)],
            chosen: HashMap::new(),
            system: None,
            loaded: HashMap::new(),
        }
    }

    fn covers(&self, i: usize, c: char) -> bool {
        let f = &self.faces[i];
        match &f.rb {
            Some(rb) => rb.glyph_index(c).is_some(),
            None => ttf_parser::Face::parse(f.bytes.get(), f.index).is_ok_and(|p| p.glyph_index(c).is_some()),
        }
    }

    fn font_for(&mut self, c: char, bold: bool) -> usize {
        if let Some(&i) = self.chosen.get(&(c, bold)) {
            return i;
        }
        let first = if bold { F_BOLD } else { F_REGULAR };
        let i = [first, F_REGULAR, F_ARABIC]
            .into_iter()
            .find(|&i| self.covers(i, c))
            .or_else(|| self.system_font(c))
            .unwrap_or(first);
        self.chosen.insert((c, bold), i);
        i
    }

    /// A font on this computer that has the character: emoji and CJK fonts first.
    fn system_font(&mut self, c: char) -> Option<usize> {
        if c.is_whitespace() || c.is_control() {
            return None;
        }
        let db = self.system.get_or_insert_with(|| {
            let mut d = fontdb::Database::new();
            d.load_system_fonts();
            d
        });
        const EMOJI: [&str; 4] = ["Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", "Twemoji"];
        const OTHER: [&str; 14] = [
            "PingFang SC",
            "Hiragino Sans",
            "Apple SD Gothic Neo",
            "Microsoft YaHei",
            "Yu Gothic",
            "Malgun Gothic",
            "Noto Sans CJK SC",
            "Noto Sans CJK JP",
            "Kohinoor Devanagari",
            "Nirmala UI",
            "Noto Sans",
            "Segoe UI Symbol",
            "Arial Unicode MS",
            "DejaVu Sans",
        ];
        let emoji = is_emoji(c);
        let rank = |f: &fontdb::FaceInfo| -> (usize, u16, bool) {
            let fam = f.families.first().map(|x| x.0.as_str()).unwrap_or("");
            let e = EMOJI.iter().position(|x| *x == fam);
            let o = OTHER.iter().position(|x| *x == fam);
            let r = match (emoji, e, o) {
                (true, Some(p), _) => p,
                (true, None, Some(p)) => 10 + p,
                (false, None, Some(p)) => p,
                (false, Some(p), _) => 40 + p,
                _ => 100,
            };
            (r, f.weight.0.abs_diff(400), f.style != fontdb::Style::Normal)
        };
        let mut ids: Vec<(fontdb::ID, (usize, u16, bool))> = db.faces().map(|f| (f.id, rank(f))).collect();
        ids.sort_by_key(|x| x.1);
        let id = ids.into_iter().map(|x| x.0).find(|&id| {
            db.with_face_data(id, |d, i| ttf_parser::Face::parse(d, i).is_ok_and(|f| f.glyph_index(c).is_some()))
                .unwrap_or(false)
        })?;
        if let Some(&i) = self.loaded.get(&id) {
            return Some(i);
        }
        let (bytes, index) = db.with_face_data(id, |d, i| (Arc::new(d.to_vec()), i))?;
        let font = Font::new(bytes.clone().into(), index)?;
        self.faces.push(FaceData { bytes: Bytes::Owned(bytes), index, font, rb: None });
        let i = self.faces.len() - 1;
        self.loaded.insert(id, i);
        Some(i)
    }

    /// Shapes `text` with one font. Glyph advances are per 1 pt of font size.
    fn shape(&self, i: usize, text: &str, rtl: bool) -> Vec<KrillaGlyph> {
        let f = &self.faces[i];
        let parsed;
        let rb = match &f.rb {
            Some(rb) => rb,
            None => match rustybuzz::Face::from_slice(f.bytes.get(), f.index) {
                Some(p) => {
                    parsed = p;
                    &parsed
                }
                None => return vec![],
            },
        };
        let upem = rb.units_per_em() as f32;
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(text);
        buf.guess_segment_properties();
        buf.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
        let out = rustybuzz::shape(rb, &[], buf);
        let mut starts: Vec<usize> = out.glyph_infos().iter().map(|g| g.cluster as usize).collect();
        starts.sort_unstable();
        starts.dedup();
        let end_of = |s: usize| starts.iter().find(|&&x| x > s).copied().unwrap_or(text.len());
        out.glyph_infos()
            .iter()
            .zip(out.glyph_positions())
            .map(|(g, p)| {
                let s = g.cluster as usize;
                KrillaGlyph::new(
                    GlyphId::new(g.glyph_id),
                    p.x_advance as f32 / upem,
                    p.x_offset as f32 / upem,
                    p.y_offset as f32 / upem,
                    p.y_advance as f32 / upem,
                    s..end_of(s),
                    None,
                )
            })
            .collect()
    }
}

fn is_emoji(c: char) -> bool {
    let u = c as u32;
    (0x1F000..=0x1FAFF).contains(&u) || (0x2600..=0x27BF).contains(&u) || (0x2B00..=0x2BFF).contains(&u)
}

/// Marks, joiners and selectors that must use the same font as the character before them.
fn joins_previous(c: char) -> bool {
    let u = c as u32;
    matches!(u,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F
        | 0x0670 | 0x06D6..=0x06ED | 0x0900..=0x0903 | 0x093A..=0x094F | 0x1AB0..=0x1AFF
        | 0x1DC0..=0x1DFF | 0x200C | 0x200D | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F
        | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
}

/// Characters a line can break before and after, as well as after spaces.
fn is_cjk(c: char) -> bool {
    let u = c as u32;
    matches!(u, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

// ---------- Layout ----------

#[derive(Clone)]
struct Run {
    font: usize,
    glyphs: Vec<KrillaGlyph>,
    text: Arc<str>,
    /// Offset from the line's start, in points.
    x: f32,
}

#[derive(Clone)]
pub struct Line {
    runs: Vec<Run>,
    pub width: f32,
    pub rtl: bool,
    size: f32,
}

/// A piece of a paragraph with one font and one direction, shaped.
struct Piece {
    start: usize,
    end: usize,
    font: usize,
    text: Arc<str>,
    glyphs: Vec<KrillaGlyph>,
}

impl Fonts {
    /// Lays out text in lines no wider than `max` points.
    pub fn layout(&mut self, text: &str, size: f32, bold: bool, max: f32) -> Vec<Line> {
        let clean = text.replace("\r\n", "\n").replace(['\r', '\u{2028}', '\u{2029}'], "\n");
        let mut out = Vec::new();
        for para in clean.split('\n') {
            out.extend(self.paragraph(para, size, bold, max));
        }
        out
    }

    fn paragraph(&mut self, para: &str, size: f32, bold: bool, max: f32) -> Vec<Line> {
        if para.trim().is_empty() {
            return vec![Line { runs: vec![], width: 0.0, rtl: false, size }];
        }
        let bidi = BidiInfo::new(para, None);
        let Some(pinfo) = bidi.paragraphs.first() else {
            return vec![];
        };
        let rtl_para = pinfo.level.is_rtl();

        // Split into pieces of one font and one direction.
        let mut pieces: Vec<Piece> = Vec::new();
        let mut cur: Option<(usize, usize, bool)> = None; // (start, font, rtl)
        let mut prev_font = None;
        for (i, c) in para.char_indices() {
            let rtl = bidi.levels[i].is_rtl();
            let font = match prev_font {
                Some(p) if joins_previous(c) => p,
                // Spaces after emoji or other system-font text go back to the bundled font: emoji fonts have very wide spaces.
                Some(p) if self.covers(p, c) && !(is_emoji(c) && p <= F_ARABIC) && !(c.is_whitespace() && p > F_ARABIC) => p,
                _ => self.font_for(c, bold),
            };
            prev_font = Some(font);
            match cur {
                Some((s, f, r)) if f == font && r == rtl => {
                    let _ = s;
                }
                Some((s, f, r)) => {
                    pieces.push(self.piece(para, s, i, f, r));
                    cur = Some((i, font, rtl));
                }
                None => cur = Some((i, font, rtl)),
            }
        }
        if let Some((s, f, r)) = cur {
            pieces.push(self.piece(para, s, para.len(), f, r));
        }

        // Prefix sums of advances by byte offset (each glyph counted at its cluster).
        let mut adv = vec![0f32; para.len() + 1];
        for p in &pieces {
            for g in &p.glyphs {
                adv[p.start + g.text_range.start] += g.x_advance * size;
            }
        }
        let mut sum = vec![0f32; para.len() + 1];
        for i in 0..para.len() {
            sum[i + 1] = sum[i] + adv[i];
        }
        let width = |a: usize, b: usize| {
            let b = a + para[a..b].trim_end().len();
            sum[b] - sum[a]
        };

        // Break opportunities, in order: after spaces, around CJK characters, and the end.
        let mut breaks: Vec<usize> = Vec::new();
        let mut prev: Option<char> = None;
        for (i, c) in para.char_indices() {
            if let Some(p) = prev
                && i > 0
                && ((p.is_whitespace() && !c.is_whitespace()) || is_cjk(c) || is_cjk(p))
                && !joins_previous(c)
            {
                breaks.push(i);
            }
            prev = Some(c);
        }
        breaks.push(para.len());

        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        let mut last_ok: Option<usize> = None;
        let mut k = 0;
        while k < breaks.len() {
            let b = breaks[k];
            if width(start, b) <= max {
                last_ok = Some(b);
                k += 1;
                continue;
            }
            if let Some(ok) = last_ok.filter(|&o| o > start) {
                ranges.push((start, ok));
                start = ok;
                last_ok = None;
                continue;
            }
            // One word wider than the line: break it between characters.
            let mut end = start;
            for (j, c) in para[start..b].char_indices() {
                let next = start + j + c.len_utf8();
                if width(start, next) > max && end > start {
                    break;
                }
                end = next;
            }
            while end < b && para[end..].chars().next().is_some_and(joins_previous) {
                end += para[end..].chars().next().unwrap().len_utf8();
            }
            ranges.push((start, end));
            start = end;
            last_ok = None;
            if start >= b {
                k += 1;
            }
        }
        if start < para.len() {
            ranges.push((start, para.len()));
        }

        ranges
            .into_iter()
            .map(|(a, b)| {
                let b = a + para[a..b].trim_end().len();
                let mut runs = Vec::new();
                let mut x = 0f32;
                if b > a {
                    let (_, vis) = bidi.visual_runs(pinfo, a..b);
                    for vr in vis {
                        let rtl = bidi.levels[vr.start].is_rtl();
                        let mut ps: Vec<&Piece> = pieces.iter().filter(|p| p.start < vr.end && p.end > vr.start).collect();
                        if rtl {
                            ps.reverse();
                        }
                        for p in ps {
                            let glyphs: Vec<KrillaGlyph> = p
                                .glyphs
                                .iter()
                                .filter(|g| {
                                    let at = p.start + g.text_range.start;
                                    at >= vr.start && at < vr.end
                                })
                                .cloned()
                                .collect();
                            if glyphs.is_empty() {
                                continue;
                            }
                            let w: f32 = glyphs.iter().map(|g| g.x_advance * size).sum();
                            runs.push(Run { font: p.font, glyphs, text: p.text.clone(), x });
                            x += w;
                        }
                    }
                }
                Line { runs, width: x, rtl: rtl_para, size }
            })
            .collect()
    }

    fn piece(&self, para: &str, s: usize, e: usize, font: usize, rtl: bool) -> Piece {
        let text: Arc<str> = Arc::from(&para[s..e]);
        Piece { start: s, end: e, font, glyphs: self.shape(font, &text, rtl), text }
    }
}

// ---------- Pages ----------

enum Item {
    Rect { x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgb },
    Text { x: f32, y: f32, line: Line, color: Rgb },
    Image { x: f32, y: f32, w: f32, h: f32, image: Image },
}

/// An image file for a chat bubble. Formats other than JPEG, PNG, GIF and WebP are skipped.
pub fn image(data: Vec<u8>) -> Option<Image> {
    let d = |v: &Vec<u8>| krilla::Data::from(v.clone());
    let head = data.get(..12)?.to_vec();
    let img = if head.starts_with(&[0xFF, 0xD8]) {
        Image::from_jpeg(d(&data), true)
    } else if head.starts_with(b"\x89PNG") {
        Image::from_png(d(&data), true)
    } else if head.starts_with(b"GIF8") {
        Image::from_gif(d(&data), true)
    } else if head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        Image::from_webp(d(&data), true)
    } else {
        return None;
    };
    img.ok()
}

/// Rows inside a chat bubble.
enum Row {
    Line(Line, Rgb),
    Image(Image, f32, f32),
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Line(l, _) => l.size * 1.4,
            Row::Image(_, _, h) => h + 4.0,
        }
    }
    fn width(&self) -> f32 {
        match self {
            Row::Line(l, _) => l.width,
            Row::Image(_, w, _) => *w,
        }
    }
}

/// Builds the pages of one PDF, top to bottom, then writes them.
pub struct Writer<'a> {
    fonts: &'a mut Fonts,
    title: String,
    pages: Vec<Vec<Item>>,
    y: f32,
}

impl<'a> Writer<'a> {
    pub fn new(fonts: &'a mut Fonts, title: &str) -> Writer<'a> {
        Writer { fonts, title: title.to_string(), pages: vec![vec![]], y: MARGIN }
    }

    fn new_page(&mut self) {
        self.pages.push(vec![]);
        self.y = MARGIN;
    }

    /// Starts a new page unless `h` points still fit on this one (or the page is empty).
    fn ensure(&mut self, h: f32) {
        if self.y + h > BOTTOM && self.y > MARGIN + 0.5 {
            self.new_page();
        }
    }

    fn push(&mut self, item: Item) {
        self.pages.last_mut().unwrap().push(item);
    }

    pub fn gap(&mut self, h: f32) {
        self.y += h;
    }

    fn lines(&mut self, text: &str, size: f32, bold: bool, color: Rgb, center: bool) {
        for line in self.fonts.layout(text, size, bold, CONTENT_W) {
            let h = size * 1.4;
            self.ensure(h);
            let x = if center {
                MARGIN + (CONTENT_W - line.width) / 2.0
            } else if line.rtl {
                MARGIN + CONTENT_W - line.width
            } else {
                MARGIN
            };
            let y = self.y + size * 1.05;
            self.push(Item::Text { x, y, line, color });
            self.y += h;
        }
    }

    pub fn heading(&mut self, text: &str) {
        self.lines(text, 18.0, true, INK, false);
        self.y += 2.0;
    }

    pub fn meta(&mut self, text: &str) {
        self.lines(text, 9.0, false, MUTED, false);
    }

    pub fn paragraphs(&mut self, text: &str, size: f32) {
        self.lines(text, size, false, INK, false);
    }

    pub fn day(&mut self, text: &str) {
        self.y += 10.0;
        self.ensure(40.0);
        self.lines(text, 8.5, false, MUTED, true);
        self.y += 4.0;
    }

    /// One chat message: an optional sender, a bubble with text, images and attachment
    /// names, and the time below it. Sent messages sit on the right.
    pub fn bubble(&mut self, me: bool, sender: Option<&str>, text: &str, images: Vec<Image>, others: &[String], time: &str) {
        const PAD_X: f32 = 10.0;
        const PAD_Y: f32 = 6.0;
        let max_w = CONTENT_W * 0.72;
        let inner = max_w - 2.0 * PAD_X;
        let (bg, ink) = if me { (ME_BG, ME_INK) } else { (THEM_BG, INK) };
        let mut rows: Vec<Row> = Vec::new();
        if !text.is_empty() {
            for l in self.fonts.layout(text, 10.5, false, inner) {
                rows.push(Row::Line(l, ink));
            }
        }
        for img in images {
            let (w, h) = img.size();
            let (w, h) = (w.max(1) as f32, h.max(1) as f32);
            let scale = (220.0 / w).min(260.0 / h).min(1.0);
            rows.push(Row::Image(img, w * scale, h * scale));
        }
        for o in others {
            for l in self.fonts.layout(&format!("[{o}]"), 9.5, false, inner) {
                rows.push(Row::Line(l, ink));
            }
        }
        if rows.is_empty() {
            return;
        }
        let bubble_w = rows.iter().map(Row::width).fold(0f32, f32::max).max(16.0) + 2.0 * PAD_X;
        let x = if me { MARGIN + CONTENT_W - bubble_w } else { MARGIN };
        let first_h = rows[0].height() + 2.0 * PAD_Y;
        let label = sender.map(|s| self.fonts.layout(s, 8.0, false, max_w));
        let label_h = label.as_ref().map(|l| l.len() as f32 * 11.2).unwrap_or(0.0);
        let total: f32 = rows.iter().map(Row::height).sum::<f32>() + 2.0 * PAD_Y + label_h + 12.0;
        self.ensure(if total <= BOTTOM - MARGIN { total } else { label_h + first_h });
        if let Some(label) = label {
            for l in label {
                let y = self.y + 8.0;
                let lx = if me { MARGIN + CONTENT_W - l.width - 6.0 } else { MARGIN + 6.0 };
                self.push(Item::Text { x: lx, y, line: l, color: MUTED });
                self.y += 11.2;
            }
        }
        let mut rows = rows.into_iter().peekable();
        while rows.peek().is_some() {
            // As many rows as fit on this page; a bubble taller than a page continues on the next.
            let top = self.y;
            let mut y = top + PAD_Y;
            let mut items = Vec::new();
            while let Some(r) = rows.peek() {
                let h = r.height();
                if !items.is_empty() && y + h + PAD_Y > BOTTOM {
                    break;
                }
                let r = rows.next().unwrap();
                match r {
                    Row::Line(line, color) => {
                        let lx = if line.rtl { x + bubble_w - PAD_X - line.width } else { x + PAD_X };
                        let size = line.size;
                        items.push(Item::Text { x: lx, y: y + size * 1.05, line, color });
                    }
                    Row::Image(image, w, hh) => {
                        items.push(Item::Image { x: x + PAD_X, y: y + 2.0, w, h: hh, image });
                    }
                }
                y += h;
            }
            let h = y + PAD_Y - top;
            self.push(Item::Rect { x, y: top, w: bubble_w, h, r: 10.0, color: bg });
            for it in items {
                self.push(it);
            }
            self.y = top + h;
            if rows.peek().is_some() {
                self.new_page();
            }
        }
        if !time.is_empty() {
            let t = self.fonts.layout(time, 7.5, false, max_w);
            if let Some(l) = t.into_iter().next() {
                let tx = if me { MARGIN + CONTENT_W - l.width - 6.0 } else { MARGIN + 6.0 };
                self.push(Item::Text { x: tx, y: self.y + 9.0, line: l, color: MUTED });
            }
            self.y += 12.0;
        }
        self.y += 4.0;
    }

    /// Writes the PDF, with "Page n of N" at the foot of each page.
    pub fn finish(mut self) -> Result<Vec<u8>, String> {
        let n = self.pages.len();
        for i in 0..n {
            let foot = format!("{} · Page {} of {n}", self.title, i + 1);
            if let Some(mut l) = self.fonts.layout(&foot, 8.0, false, CONTENT_W).into_iter().next() {
                l.rtl = false;
                let x = MARGIN + (CONTENT_W - l.width) / 2.0;
                self.pages[i].push(Item::Text { x, y: PAGE_H - 30.0, line: l, color: MUTED });
            }
        }
        let mut doc = Document::new();
        doc.set_metadata(Metadata::new().title(self.title.clone()).creator("iDeviceX".into()));
        for items in &self.pages {
            let mut page = doc.start_page_with(PageSettings::from_wh(PAGE_W, PAGE_H).unwrap());
            let mut s = page.surface();
            for it in items {
                draw(&mut s, self.fonts, it);
            }
            s.finish();
            page.finish();
        }
        doc.finish().map_err(|e| format!("Could not write the PDF: {e:?}"))
    }
}

fn fill(c: Rgb) -> Fill {
    Fill { paint: rgb::Color::new(c.0, c.1, c.2).into(), opacity: NormalizedF32::ONE, rule: FillRule::NonZero }
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<KPath> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r * 0.5523;
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    p.close();
    p.finish()
}

fn draw(s: &mut Surface, fonts: &Fonts, it: &Item) {
    match it {
        Item::Rect { x, y, w, h, r, color } => {
            if let Some(p) = rounded(*x, *y, *w, *h, *r) {
                s.set_fill(Some(fill(*color)));
                s.draw_path(&p);
            }
        }
        Item::Text { x, y, line, color } => {
            s.set_fill(Some(fill(*color)));
            for run in &line.runs {
                s.draw_glyphs(
                    Point::from_xy(x + run.x, *y),
                    &run.glyphs,
                    fonts.faces[run.font].font.clone(),
                    &run.text,
                    line.size,
                    false,
                );
            }
        }
        Item::Image { x, y, w, h, image } => {
            if let Some(size) = Size::from_wh(*w, *h) {
                s.push_transform(&Transform::from_translate(*x, *y));
                s.draw_image(image.clone(), size);
                s.pop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_fit_and_long_words_break() {
        let mut f = Fonts::new();
        let lines = f.layout("The quick brown fox jumps over the lazy dog again and again", 12.0, false, 120.0);
        assert!(lines.len() > 2);
        assert!(lines.iter().all(|l| l.width <= 120.0 + 0.01), "{:?}", lines.iter().map(|l| l.width).collect::<Vec<_>>());
        let long = f.layout(&"x".repeat(200), 12.0, false, 100.0);
        assert!(long.len() > 3 && long.iter().all(|l| l.width <= 100.01));
        assert_eq!(f.layout("one\n\nthree", 12.0, false, 300.0).len(), 3);
    }

    #[test]
    fn arabic_is_right_to_left_with_its_own_font() {
        let mut f = Fonts::new();
        let l = &f.layout("سلام دنیا", 12.0, false, 300.0)[0];
        assert!(l.rtl);
        assert!(l.runs.iter().all(|r| r.font == F_ARABIC));
        let mixed = &f.layout("Hello سلام world", 12.0, false, 300.0)[0];
        assert!(!mixed.rtl);
        let fonts: Vec<usize> = mixed.runs.iter().map(|r| r.font).collect();
        assert_eq!((fonts[0], *fonts.last().unwrap()), (F_REGULAR, F_REGULAR));
        assert!(fonts.contains(&F_ARABIC));
    }

    #[test]
    fn writes_a_chat_pdf() {
        let mut f = Fonts::new();
        let mut w = Writer::new(&mut f, "Chat with Priya");
        w.heading("Chat with Priya");
        w.meta("3 messages");
        w.day("Tuesday 8 December 2026");
        for i in 0..60 {
            w.bubble(i % 2 == 0, Some("Priya"), &format!("Message {i}: are we still on for Friday? سلام"), vec![], &["photo.heic".into()], "09:15");
        }
        w.bubble(false, None, &"long ".repeat(3000), vec![], &[], "09:16");
        let pdf = w.finish().unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.len() > 1000);
    }
}

#[cfg(test)]
mod sample {
    use super::*;

    /// Writes a sample chat to $IDEVICEX_PDF_OUT, to look at the layout by eye.
    #[test]
    #[ignore]
    fn write_sample_chat() {
        let Ok(out) = std::env::var("IDEVICEX_PDF_OUT") else { return };
        let mut f = Fonts::new();
        let mut w = Writer::new(&mut f, "Book club");
        w.heading("Book club");
        w.meta("6 messages · +447700900123, sam@example.org · exported from a backup of Sam's iPhone by iDeviceX");
        w.gap(4.0);
        w.day("Tuesday 8 December 2026");
        w.bubble(false, Some("Priya Shah"), "Are we still on for Friday? 🎉", vec![], &[], "09:15");
        w.bubble(true, None, "Yes! 7pm at the usual place & bring \"snacks\"", vec![], &[], "09:17");
        w.bubble(false, Some("Ali"), "سلام دوستان، من هم میام", vec![], &["IMG_0001.HEIC".into()], "09:20");
        w.bubble(false, Some("Mei"), "好的，我们周五见！", vec![], &[], "09:21");
        w.bubble(true, None, &"A longer message that wraps over several lines to show how the bubble grows. ".repeat(4), vec![], &[], "09:30");
        w.day("Wednesday 9 December 2026");
        w.bubble(false, Some("Priya Shah"), "👍🏽 See you there", vec![], &[], "08:01");
        std::fs::write(out, w.finish().unwrap()).unwrap();
    }
}
