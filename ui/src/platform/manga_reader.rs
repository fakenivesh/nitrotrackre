use std::{
    collections::{HashMap, VecDeque},
    io::{self, Write},
    path::{Path, PathBuf},
};

use image::{
    DynamicImage, ImageReader, RgbImage,
    imageops::{self, FilterType as ResizeFilter},
};
use ratatui::layout::Rect;

pub const STRIP_IMAGE_ID: u32 = 4242;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderMode {
    Page,
    Strip,
}

#[derive(Debug, Clone)]
pub struct StripSegment {
    pub path: PathBuf,
    pub y_start: u32,
    pub height: u32,
}

pub struct MangaReaderState {
    pub pages: Vec<PathBuf>,
    pub page_idx: usize,
    pub mode: ReaderMode,
    pub segments: Vec<StripSegment>,
    pub strip_width: u32,
    pub total_height: u32,
    pub scroll_y: u32,
    pub last_slice_h: u32,
    /// Percentage of terminal width used by the strip column (40..=100).
    pub width_pct: u16,
    cached_pages: HashMap<usize, RgbImage>,
    cache_order: VecDeque<usize>,
    last_slice_key: Option<(u32, u32, u32)>,
    last_slice_rgb: Option<(u32, u32, Vec<u8>)>,
}

impl MangaReaderState {
    pub fn new(pages: Vec<PathBuf>) -> Self {
        let mut widths = Vec::with_capacity(pages.len());
        let mut raw_dims = Vec::with_capacity(pages.len());
        let mut looks_like_strip = false;

        for path in &pages {
            let (w, h) = read_dimensions(path).unwrap_or((800, 1200));
            if w > 0 && (h as f64 / w as f64) > 2.2 {
                looks_like_strip = true;
            }
            if w > 0 {
                widths.push(w);
            }
            raw_dims.push((w.max(1), h.max(1)));
        }
        widths.sort_unstable();
        let mut strip_width = widths
            .get(widths.len() / 2)
            .copied()
            .unwrap_or(800)
            .clamp(320, 1080);
        if strip_width == 0 {
            strip_width = 800;
        }

        let mut segments = Vec::with_capacity(pages.len());
        let mut cursor_y: u32 = 0;
        for (path, (w, h)) in pages.iter().zip(raw_dims) {
            let scaled_h = if w == strip_width {
                h
            } else {
                ((h as u64 * strip_width as u64) / w as u64).max(1) as u32
            };
            segments.push(StripSegment {
                path: path.clone(),
                y_start: cursor_y,
                height: scaled_h,
            });
            cursor_y = cursor_y.saturating_add(scaled_h);
        }

        let mode = if looks_like_strip {
            ReaderMode::Strip
        } else {
            ReaderMode::Page
        };

        Self {
            pages,
            page_idx: 0,
            mode,
            segments,
            strip_width,
            total_height: cursor_y.max(1),
            scroll_y: 0,
            last_slice_h: 1100,
            width_pct: 0, // 0 = auto portrait column width
            cached_pages: HashMap::new(),
            cache_order: VecDeque::new(),
            last_slice_key: None,
            last_slice_rgb: None,
        }
    }

    pub fn current_segment_index(&self) -> usize {
        match self.mode {
            ReaderMode::Page => self.page_idx,
            ReaderMode::Strip => self
                .segments
                .iter()
                .position(|s| self.scroll_y < s.y_start.saturating_add(s.height))
                .unwrap_or_else(|| self.segments.len().saturating_sub(1)),
        }
    }

    pub fn scroll_percent(&self) -> u16 {
        if self.total_height == 0 {
            return 0;
        }
        (((self.scroll_y as u64) * 100) / (self.total_height as u64)).min(100) as u16
    }

    pub fn toggle_mode(&mut self) {
        match self.mode {
            ReaderMode::Page => {
                if let Some(seg) = self.segments.get(self.page_idx) {
                    self.scroll_y = seg.y_start;
                }
                self.mode = ReaderMode::Strip;
            }
            ReaderMode::Strip => {
                self.page_idx = self.current_segment_index();
                self.mode = ReaderMode::Page;
            }
        }
        self.invalidate_slice();
    }

    pub fn invalidate_slice(&mut self) {
        self.last_slice_key = None;
        self.last_slice_rgb = None;
    }

    pub fn effective_width_pct(
        &self,
        frame_area: Rect,
        term_cols: u16,
        term_rows: u16,
        term_px_w: u16,
        term_px_h: u16,
    ) -> u16 {
        if self.width_pct > 0 {
            return self.width_pct.clamp(25, 100);
        }
        // Auto-size to a ~0.78 portrait aspect column so long strips aren't zoomed ultra-wide.
        let outer_w = frame_area.width.saturating_sub(2).max(1) as f64;
        let outer_h = frame_area.height.saturating_sub(3).max(1) as f64;
        let (cell_w, cell_h) = if term_cols > 0 && term_rows > 0 && term_px_w > 0 && term_px_h > 0 {
            (
                term_px_w as f64 / term_cols as f64,
                term_px_h as f64 / term_rows as f64,
            )
        } else {
            (1.0, 2.0)
        };
        let avail_px_w = outer_w * cell_w;
        let avail_px_h = outer_h * cell_h;
        let ideal_px_w = avail_px_h * 0.78;
        let pct = ((ideal_px_w / avail_px_w.max(1.0)) * 100.0).round() as u16;
        pct.clamp(35, 96)
    }

    pub fn adjust_width(
        &mut self,
        delta: i16,
        frame_area: Rect,
        term_cols: u16,
        term_rows: u16,
        term_px_w: u16,
        term_px_h: u16,
    ) -> u16 {
        let base = self.effective_width_pct(frame_area, term_cols, term_rows, term_px_w, term_px_h);
        let next = (base as i16 + delta).clamp(25, 100) as u16;
        self.width_pct = next;
        self.invalidate_slice();
        next
    }

    pub fn strip_viewport_rect(
        &self,
        frame_area: Rect,
        term_cols: u16,
        term_rows: u16,
        term_px_w: u16,
        term_px_h: u16,
    ) -> Rect {
        let outer = Rect {
            x: frame_area.x,
            y: frame_area.y,
            width: frame_area.width,
            height: frame_area.height.saturating_sub(1),
        };
        if self.mode == ReaderMode::Page || outer.width <= 36 {
            return outer;
        }
        let pct = self.effective_width_pct(frame_area, term_cols, term_rows, term_px_w, term_px_h);
        if pct >= 100 {
            return outer;
        }
        let target_w = ((outer.width as u32 * pct as u32) / 100)
            .max(28)
            .min(outer.width as u32) as u16;
        let x = outer.x + outer.width.saturating_sub(target_w) / 2;
        Rect {
            x,
            y: outer.y,
            width: target_w,
            height: outer.height,
        }
    }

    pub fn strip_slice_height(&self, area: Rect, term_cols: u16, term_rows: u16, term_px_w: u16, term_px_h: u16) -> u32 {
        let inner_cols = area.width.saturating_sub(2).max(1) as f64;
        let inner_rows = area.height.saturating_sub(2).max(1) as f64;
        let (vp_w, vp_h) = if term_cols > 0 && term_rows > 0 && term_px_w > 0 && term_px_h > 0 {
            let cell_w = term_px_w as f64 / term_cols as f64;
            let cell_h = term_px_h as f64 / term_rows as f64;
            (inner_cols * cell_w, inner_rows * cell_h)
        } else {
            // Reasonable 1:2 terminal cell aspect fallback when pixel dimensions are unavailable.
            (inner_cols, inner_rows * 2.0)
        };
        let slice_h = (self.strip_width as f64 * (vp_h / vp_w.max(1.0))).round() as u32;
        slice_h.clamp(120, self.total_height.max(120))
    }

    pub fn max_scroll_y(&self, slice_h: u32) -> u32 {
        self.total_height.saturating_sub(slice_h)
    }

    pub fn scroll_by(&mut self, delta: i32, slice_h: u32) -> bool {
        let max_y = self.max_scroll_y(slice_h);
        let next = if delta >= 0 {
            self.scroll_y.saturating_add(delta as u32).min(max_y)
        } else {
            self.scroll_y.saturating_sub((-delta) as u32)
        };
        let changed = next != self.scroll_y;
        self.scroll_y = next;
        changed
    }

    pub fn render_key(&self) -> u64 {
        match self.mode {
            ReaderMode::Page => self.page_idx as u64,
            ReaderMode::Strip => ((self.scroll_y as u64) << 16) | u64::from(self.width_pct) | (1_u64 << 63),
        }
    }

    pub fn render_strip_rgb(&mut self, slice_h: u32) -> Result<(u32, u32, &[u8]), String> {
        self.last_slice_h = slice_h;
        let max_y = self.max_scroll_y(slice_h);
        if self.scroll_y > max_y {
            self.scroll_y = max_y;
        }
        let actual_h = slice_h
            .min(self.total_height.saturating_sub(self.scroll_y))
            .max(1);
        let key = (self.scroll_y, actual_h, self.strip_width);
        if self.last_slice_key == Some(key) && self.last_slice_rgb.is_some() {
            let (w, h, bytes) = self.last_slice_rgb.as_ref().unwrap();
            return Ok((*w, *h, bytes.as_slice()));
        }

        let view_start = self.scroll_y;
        let view_end = view_start.saturating_add(actual_h);
        let strip_width = self.strip_width;
        let row_bytes = (strip_width as usize) * 3;
        let mut canvas = RgbImage::new(strip_width, actual_h);

        let mut intersecting = Vec::new();
        for (idx, seg) in self.segments.iter().enumerate() {
            let seg_end = seg.y_start.saturating_add(seg.height);
            if seg_end > view_start && seg.y_start < view_end {
                intersecting.push((idx, seg.y_start, seg.height));
            }
        }

        for (idx, seg_y_start, seg_h) in intersecting {
            let img = self.get_or_load_segment(idx, seg_h)?;
            let seg_end = seg_y_start.saturating_add(seg_h);
            let copy_start = view_start.max(seg_y_start);
            let copy_end = view_end.min(seg_end);
            let src_y = copy_start - seg_y_start;
            let dst_y = copy_start - view_start;
            let rows_to_copy = copy_end - copy_start;

            let src_raw = img.as_raw();
            let dst_raw = canvas.as_mut();
            for row in 0..(rows_to_copy as usize) {
                let s_off = (src_y as usize + row) * row_bytes;
                let d_off = (dst_y as usize + row) * row_bytes;
                if s_off + row_bytes <= src_raw.len() && d_off + row_bytes <= dst_raw.len() {
                    dst_raw[d_off..d_off + row_bytes]
                        .copy_from_slice(&src_raw[s_off..s_off + row_bytes]);
                }
            }
        }

        self.last_slice_key = Some(key);
        self.last_slice_rgb = Some((strip_width, actual_h, canvas.into_raw()));
        let (w, h, bytes) = self.last_slice_rgb.as_ref().unwrap();
        Ok((*w, *h, bytes.as_slice()))
    }

    fn get_or_load_segment(&mut self, idx: usize, target_h: u32) -> Result<&RgbImage, String> {
        if !self.cached_pages.contains_key(&idx) {
            let path = &self.segments[idx].path;
            let decoded = load_rgb_image(path, self.strip_width, target_h)?;
            if self.cached_pages.len() >= 12 {
                if let Some(evict) = self.cache_order.pop_front() {
                    self.cached_pages.remove(&evict);
                }
            }
            self.cached_pages.insert(idx, decoded);
            self.cache_order.push_back(idx);
        }
        self.cached_pages
            .get(&idx)
            .ok_or_else(|| "Missing decoded page in cache".to_owned())
    }
}

/// Atomically replace and display `STRIP_IMAGE_ID` via Kitty Graphics Protocol without clearing first.
pub fn kitty_draw_rgb_atomic(
    width: u32,
    height: u32,
    rgb: &[u8],
    area: Rect,
    slice_h: u32,
) -> io::Result<()> {
    let max_cols = area.width.saturating_sub(2);
    let max_rows = area.height.saturating_sub(2);
    if max_cols == 0 || max_rows == 0 || width == 0 || height == 0 {
        return Ok(());
    }
    let rows = if height < slice_h {
        ((max_rows as u64 * height as u64) / slice_h.max(1) as u64).max(1) as u16
    } else {
        max_rows
    };

    let b64 = encode_base64(rgb);
    let mut out = io::BufWriter::new(io::stdout().lock());

    // Begin Kitty synchronized output + move cursor to inner top-left cell (1-based).
    // Passing `r={rows}` without `c` tells Kitty to preserve exact 1:1 pixel aspect ratio.
    write!(
        out,
        "\x1b[?2026h\x1b[{};{}H",
        area.y.saturating_add(2),
        area.x.saturating_add(2)
    )?;

    const CHUNK_SIZE: usize = 4096;
    let total_chunks = b64.len().div_ceil(CHUNK_SIZE).max(1);
    for idx in 0..total_chunks {
        let start = idx * CHUNK_SIZE;
        let end = (start + CHUNK_SIZE).min(b64.len());
        let chunk = &b64[start..end];
        let more = u8::from(idx + 1 < total_chunks);
        if idx == 0 {
            write!(
                out,
                "\x1b_Ga=T,f=24,s={width},v={height},r={rows},i={STRIP_IMAGE_ID},C=1,q=2,m={more};{chunk}\x1b\\"
            )?;
        } else {
            write!(out, "\x1b_Gm={more};{chunk}\x1b\\")?;
        }
    }

    write!(out, "\x1b[?2026l")?;
    out.flush()
}

pub fn kitty_delete_strip_image() {
    let mut out = io::stdout().lock();
    let _ = write!(out, "\x1b_Ga=d,d=I,i={STRIP_IMAGE_ID},q=2\x1b\\");
    let _ = out.flush();
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[b2 & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

fn read_dimensions(path: &Path) -> Option<(u32, u32)> {
    ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

fn load_rgb_image(path: &Path, target_w: u32, target_h: u32) -> Result<RgbImage, String> {
    let img: DynamicImage = ImageReader::open(path)
        .map_err(|e| format!("Failed to open {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("Failed to detect format of {}: {e}", path.display()))?
        .decode()
        .map_err(|e| format!("Failed to decode {}: {e}", path.display()))?;

    let rgb = img.to_rgb8();
    if rgb.width() == target_w && rgb.height() == target_h {
        Ok(rgb)
    } else {
        Ok(imageops::resize(&rgb, target_w, target_h, ResizeFilter::Triangle))
    }
}
