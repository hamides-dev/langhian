use crate::ui::rtl_editor::to_cosmic_attrs;
use cosmic_text::{Buffer, Metrics, Shaping as CosmicShaping, Wrap};
use iced::advanced::clipboard::Clipboard;
use iced::advanced::graphics::text as iced_text;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self, Alignment as TextAlignment, Shaping, Wrapping};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Shell, mouse};
use iced::border::Radius;
use iced::{
    Background, Border, Color, Element, Event, Font, Length, Padding, Pixels, Point, Rectangle,
    Size,
};
use langhian_core::detect_direction;
use unicode_segmentation::UnicodeSegmentation;

const RLM: &str = "\u{200F}";
const LRI: &str = "\u{2066}";
const PDI: &str = "\u{2069}";

#[derive(Debug, Clone, PartialEq)]
pub struct RtlSpan<Link = ()> {
    pub text: String,
    pub font: Font,
    pub size: Option<f32>,
    pub color: Color,
    pub background: Option<Color>,
    pub border_color: Option<Color>,
    pub border_radius: f32,
    pub padding: Padding,
    pub underline: bool,
    pub is_code: bool,
    pub link: Option<Link>,
}

impl<Link> RtlSpan<Link> {
    pub fn plain(text: impl Into<String>, font: Font, color: Color) -> Self {
        Self {
            text: text.into(),
            font,
            size: None,
            color,
            background: None,
            border_color: None,
            border_radius: 0.0,
            padding: Padding::ZERO,
            underline: false,
            is_code: false,
            link: None,
        }
    }
}

pub fn rtl_rich_text<'a, Link, Message, Theme, Renderer>(
    spans: Vec<RtlSpan<Link>>,
) -> RtlRichText<'a, Link, Message, Theme, Renderer>
where
    Link: Clone + PartialEq + 'static,
    Renderer: text::Renderer<Font = Font>,
{
    RtlRichText::new(spans)
}

pub struct RtlRichText<'a, Link, Message, Theme = iced::Theme, Renderer = iced::Renderer>
where
    Link: Clone + PartialEq + 'static,
    Renderer: text::Renderer<Font = Font>,
{
    spans: Vec<RtlSpan<Link>>,
    base_font: Font,
    size: f32,
    line_height: text::LineHeight,
    paragraph_spacing: f32,
    lang_hint: Option<String>,
    default_color: Color,
    width: Length,
    on_link_click: Option<Box<dyn Fn(Link) -> Message + 'a>>,
    _marker: std::marker::PhantomData<(Theme, Renderer)>,
}

impl<'a, Link, Message, Theme, Renderer> RtlRichText<'a, Link, Message, Theme, Renderer>
where
    Link: Clone + PartialEq + 'static,
    Renderer: text::Renderer<Font = Font>,
{
    pub fn new(spans: Vec<RtlSpan<Link>>) -> Self {
        Self {
            spans,
            base_font: Font::DEFAULT,
            size: 14.5,
            line_height: text::LineHeight::Relative(1.5),
            paragraph_spacing: 6.0,
            lang_hint: None,
            default_color: Color::WHITE,
            width: Length::Fill,
            on_link_click: None,
            _marker: std::marker::PhantomData,
        }
    }

    pub fn font(mut self, font: Font) -> Self {
        self.base_font = font;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn line_height(mut self, line_height: impl Into<text::LineHeight>) -> Self {
        self.line_height = line_height.into();
        self
    }

    pub fn paragraph_spacing(mut self, spacing: f32) -> Self {
        self.paragraph_spacing = spacing;
        self
    }

    pub fn lang_hint(mut self, lang_hint: Option<&str>) -> Self {
        self.lang_hint = lang_hint.map(ToString::to_string);
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.default_color = color;
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn on_link_click(mut self, f: impl Fn(Link) -> Message + 'a) -> Self {
        self.on_link_click = Some(Box::new(f));
        self
    }
}

#[derive(Debug, Clone)]
struct HighlightBox<Link> {
    /// X range relative to the visual line's own left edge (`0.0 .. line_width`).
    x: f32,
    width: f32,
    y_offset: f32,
    height: f32,
    background: Option<Color>,
    border_color: Option<Color>,
    border_radius: f32,
    padding: Padding,
    underline: bool,
    color: Color,
    link: Option<Link>,
}

struct VisualLine<Link, P: text::Paragraph> {
    paragraph: Option<P>,
    is_rtl: bool,
    y: f32,
    width: f32,
    height: f32,
    highlights: Vec<HighlightBox<Link>>,
}

struct LayoutCache<Link, P: text::Paragraph> {
    spans: Vec<RtlSpan<Link>>,
    max_width_q: i32,
    base_font: Font,
    size_q: i32,
    line_height_q: i32,
    paragraph_spacing_q: i32,
    lang_hint: Option<String>,
    lines: Vec<VisualLine<Link, P>>,
    total_height: f32,
    max_line_width: f32,
}

struct WidgetState<Link, P: text::Paragraph> {
    cache: Option<LayoutCache<Link, P>>,
    hovered_link: Option<(usize, usize)>,
    pressed_link: Option<(usize, usize)>,
}

impl<Link, P: text::Paragraph> Default for WidgetState<Link, P> {
    fn default() -> Self {
        Self {
            cache: None,
            hovered_link: None,
            pressed_link: None,
        }
    }
}

#[derive(Debug, Clone)]
struct WordToken {
    span_idx: usize,
    text: String,
    is_space: bool,
    est_width: f32,
}

#[derive(Debug, Clone)]
struct LineSegment {
    span_idx: usize,
    text: String,
}

fn split_spans_by_newline<Link: Clone>(spans: &[RtlSpan<Link>]) -> Vec<Vec<RtlSpan<Link>>> {
    let mut paragraphs: Vec<Vec<RtlSpan<Link>>> = vec![Vec::new()];
    for sp in spans {
        let normalized = sp.text.replace("\r\n", "\n").replace('\r', "\n");
        let mut parts = normalized.split('\n').peekable();
        while let Some(part) = parts.next() {
            if !part.is_empty() {
                let mut cloned = sp.clone();
                cloned.text = part.to_string();
                paragraphs.last_mut().expect("non-empty").push(cloned);
            }
            if parts.peek().is_some() {
                paragraphs.push(Vec::new());
            }
        }
    }
    paragraphs
}

fn tokenize_paragraph<Link>(para_spans: &[RtlSpan<Link>]) -> Vec<WordToken> {
    let mut tokens = Vec::new();
    for (span_idx, sp) in para_spans.iter().enumerate() {
        let mut cur = String::new();
        let mut cur_is_space: Option<bool> = None;
        for ch in sp.text.chars() {
            let is_sp = ch == ' ' || ch == '\t';
            match cur_is_space {
                Some(prev) if prev == is_sp => cur.push(ch),
                Some(prev) => {
                    tokens.push(WordToken {
                        span_idx,
                        text: std::mem::take(&mut cur),
                        is_space: prev,
                        est_width: 0.0,
                    });
                    cur.push(ch);
                    cur_is_space = Some(is_sp);
                }
                None => {
                    cur.push(ch);
                    cur_is_space = Some(is_sp);
                }
            }
        }
        if let Some(is_sp) = cur_is_space
            && !cur.is_empty()
        {
            tokens.push(WordToken {
                span_idx,
                text: cur,
                is_space: is_sp,
                est_width: 0.0,
            });
        }
    }
    tokens
}

fn estimate_token_widths<Link>(
    para_spans: &[RtlSpan<Link>],
    tokens: &mut [WordToken],
    base_font: Font,
    base_size: f32,
    line_height_px: f32,
    is_rtl: bool,
) {
    if tokens.is_empty() {
        return;
    }

    let mut fs_guard = iced_text::font_system()
        .write()
        .expect("lock iced font system");
    let fs = fs_guard.raw();
    let mut buf = Buffer::new(fs, Metrics::new(base_size, line_height_px));
    buf.set_wrap(fs, Wrap::None);
    buf.set_size(fs, Some(100_000.0), Some(line_height_px * 4.0));

    let base_attrs = to_cosmic_attrs(base_font);
    let mut rich_inputs: Vec<(String, cosmic_text::Attrs<'static>)> =
        Vec::with_capacity(tokens.len() + 1);
    let mut token_ranges: Vec<(usize, usize)> = Vec::with_capacity(tokens.len());
    let mut byte_cursor = 0usize;

    if is_rtl {
        rich_inputs.push((RLM.to_string(), base_attrs.clone()));
        byte_cursor += RLM.len();
    }

    for tok in tokens.iter() {
        let sp = &para_spans[tok.span_idx];
        let mut attrs = to_cosmic_attrs(sp.font);
        if let Some(sz) = sp.size {
            attrs = attrs.metrics(Metrics::new(sz, line_height_px));
        }
        let start = byte_cursor;
        let piece = if sp.is_code {
            if is_rtl {
                format!("{LRI}\u{2009}{}\u{2009}{PDI}", tok.text)
            } else {
                format!("\u{2009}{}\u{2009}", tok.text)
            }
        } else {
            tok.text.clone()
        };
        byte_cursor += piece.len();
        token_ranges.push((start, byte_cursor));
        rich_inputs.push((piece, attrs));
    }

    buf.set_rich_text(
        fs,
        rich_inputs.iter().map(|(s, a)| (s.as_str(), a.clone())),
        &base_attrs,
        CosmicShaping::Advanced,
        None,
    );

    for run in buf.layout_runs() {
        for glyph in run.glyphs {
            if let Some(tok_idx) = token_ranges
                .iter()
                .position(|&(s, e)| glyph.start >= s && glyph.start < e)
            {
                tokens[tok_idx].est_width += glyph.w;
            }
        }
    }

    for tok in tokens.iter_mut() {
        if !tok.is_space {
            let sp = &para_spans[tok.span_idx];
            if sp.is_code {
                tok.est_width += sp.padding.x();
            }
        }
    }
}

fn merge_tokens_to_segments(tokens: &[WordToken]) -> Vec<LineSegment> {
    let mut start = 0usize;
    let mut end = tokens.len();
    while start < end && tokens[start].is_space {
        start += 1;
    }
    while end > start && tokens[end - 1].is_space {
        end -= 1;
    }

    let mut segs: Vec<LineSegment> = Vec::new();
    for tok in &tokens[start..end] {
        if let Some(last) = segs.last_mut()
            && last.span_idx == tok.span_idx
        {
            last.text.push_str(&tok.text);
        } else {
            segs.push(LineSegment {
                span_idx: tok.span_idx,
                text: tok.text.clone(),
            });
        }
    }
    segs
}

fn build_line_paragraph<Link, P>(
    para_spans: &[RtlSpan<Link>],
    segments: &[LineSegment],
    base_font: Font,
    base_size: f32,
    line_height: text::LineHeight,
    line_height_px: f32,
    is_rtl: bool,
) -> (P, Vec<HighlightBox<Link>>)
where
    Link: Clone + PartialEq + 'static,
    P: text::Paragraph<Font = Font>,
{
    let mut iced_spans: Vec<text::Span<'_, Link, Font>> = Vec::with_capacity(segments.len() + 1);
    let mut owned_texts: Vec<String> = Vec::with_capacity(segments.len() + 1);
    let mut seg_meta_indices: Vec<(usize, usize)> = Vec::new(); // (meta_idx, para_span_idx)

    if is_rtl {
        owned_texts.push(RLM.to_string());
    }

    for seg in segments {
        let sp = &para_spans[seg.span_idx];
        let text_val = if sp.is_code {
            if is_rtl {
                format!("{LRI}\u{2009}{}\u{2009}{PDI}", seg.text)
            } else {
                format!("\u{2009}{}\u{2009}", seg.text)
            }
        } else {
            seg.text.clone()
        };
        let meta_idx = owned_texts.len();
        owned_texts.push(text_val);
        seg_meta_indices.push((meta_idx, seg.span_idx));
    }

    if is_rtl {
        iced_spans.push(
            text::Span::new(owned_texts[0].as_str())
                .font(base_font)
                .size(Pixels(base_size))
                .line_height(text::LineHeight::Absolute(Pixels(line_height_px))),
        );
    }

    for &(meta_idx, span_idx) in &seg_meta_indices {
        let sp = &para_spans[span_idx];
        let mut s = text::Span::new(owned_texts[meta_idx].as_str())
            .font(sp.font)
            .color(sp.color)
            .line_height(text::LineHeight::Absolute(Pixels(line_height_px)));
        if let Some(sz) = sp.size {
            s = s.size(Pixels(sz));
        }
        iced_spans.push(s);
    }

    let paragraph = P::with_spans(text::Text {
        content: iced_spans.as_slice(),
        bounds: Size::new(f32::INFINITY, f32::INFINITY),
        size: Pixels(base_size),
        line_height,
        font: base_font,
        align_x: TextAlignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: Wrapping::None,
    });

    // Compute RTL/BiDi-exact highlight/underline/link boxes using cosmic-text glyph x coordinates
    // (works around iced_graphics::Paragraph::span_bounds breaking on RTL glyph ordering).
    let needs_highlights = seg_meta_indices.iter().any(|&(_, span_idx)| {
        let sp = &para_spans[span_idx];
        sp.background.is_some() || sp.border_color.is_some() || sp.underline || sp.link.is_some()
    });

    let mut highlights = Vec::new();
    if needs_highlights {
        let para_w = paragraph.min_bounds().width;
        let mut fs_guard = iced_text::font_system()
            .write()
            .expect("lock iced font system");
        let fs = fs_guard.raw();
        let mut buf = Buffer::new(fs, Metrics::new(base_size, line_height_px));
        buf.set_wrap(fs, Wrap::None);
        buf.set_size(fs, Some(100_000.0), Some(line_height_px * 4.0));
        let base_attrs = to_cosmic_attrs(base_font);

        let mut rich_inputs: Vec<(&str, cosmic_text::Attrs<'static>)> =
            Vec::with_capacity(owned_texts.len());
        if is_rtl {
            rich_inputs.push((owned_texts[0].as_str(), base_attrs.clone().metadata(0)));
        }
        for &(meta_idx, span_idx) in &seg_meta_indices {
            let sp = &para_spans[span_idx];
            let mut attrs = to_cosmic_attrs(sp.font).metadata(meta_idx);
            if let Some(sz) = sp.size {
                attrs = attrs.metrics(Metrics::new(sz, line_height_px));
            }
            rich_inputs.push((owned_texts[meta_idx].as_str(), attrs));
        }

        buf.set_rich_text(fs, rich_inputs, &base_attrs, CosmicShaping::Advanced, None);

        let measured_w = buf.layout_runs().map(|r| r.line_w).fold(0.0_f32, f32::max);
        if is_rtl && measured_w > 0.0 {
            buf.set_size(fs, Some(measured_w), Some(line_height_px * 4.0));
        }
        let rtl_x_shift = if is_rtl { para_w - measured_w } else { 0.0 };

        for &(meta_idx, span_idx) in &seg_meta_indices {
            let sp = &para_spans[span_idx];
            if sp.background.is_none()
                && sp.border_color.is_none()
                && !sp.underline
                && sp.link.is_none()
            {
                continue;
            }
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            for run in buf.layout_runs() {
                for g in run.glyphs {
                    if g.metadata == meta_idx && g.w > 0.0 {
                        min_x = min_x.min(g.x);
                        max_x = max_x.max(g.x + g.w);
                    }
                }
            }
            if min_x.is_finite() && max_x > min_x {
                let eff_size = sp.size.unwrap_or(base_size);
                let pill_h = if sp.is_code {
                    (eff_size * 1.44)
                        .min(line_height_px - 2.0)
                        .max(eff_size + 2.0)
                } else {
                    (eff_size * 1.32).min(line_height_px)
                };
                let y_offset = ((line_height_px - pill_h) * 0.5
                    + if sp.is_code { 1.0 } else { 0.0 })
                .clamp(0.0, (line_height_px - pill_h).max(0.0));
                highlights.push(HighlightBox {
                    x: (min_x + rtl_x_shift).max(0.0),
                    width: max_x - min_x,
                    y_offset,
                    height: pill_h,
                    background: sp.background,
                    border_color: sp.border_color,
                    border_radius: sp.border_radius,
                    padding: sp.padding,
                    underline: sp.underline,
                    color: sp.color,
                    link: sp.link.clone(),
                });
            }
        }
    }

    (paragraph, highlights)
}

#[allow(clippy::too_many_arguments)]
fn split_oversized_token<Link, P>(
    para_spans: &[RtlSpan<Link>],
    tok: &WordToken,
    max_width: f32,
    base_font: Font,
    base_size: f32,
    line_height: text::LineHeight,
    line_height_px: f32,
    is_rtl: bool,
) -> Vec<(P, Vec<HighlightBox<Link>>, f32)>
where
    Link: Clone + PartialEq + 'static,
    P: text::Paragraph<Font = Font>,
{
    let graphemes: Vec<&str> = tok.text.graphemes(true).collect();
    if graphemes.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut start = 0usize;
    while start < graphemes.len() {
        let mut lo = start + 1;
        let mut hi = graphemes.len();
        let mut best_end = start + 1;

        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let chunk: String = graphemes[start..mid].concat();
            let seg = [LineSegment {
                span_idx: tok.span_idx,
                text: chunk,
            }];
            let (para, _) = build_line_paragraph::<Link, P>(
                para_spans,
                &seg,
                base_font,
                base_size,
                line_height,
                line_height_px,
                is_rtl,
            );
            if para.min_bounds().width <= max_width {
                best_end = mid;
                lo = mid + 1;
            } else if mid == start + 1 {
                best_end = mid;
                break;
            } else {
                hi = mid - 1;
            }
        }

        let chunk: String = graphemes[start..best_end].concat();
        let seg = [LineSegment {
            span_idx: tok.span_idx,
            text: chunk,
        }];
        let (para, highlights) = build_line_paragraph::<Link, P>(
            para_spans,
            &seg,
            base_font,
            base_size,
            line_height,
            line_height_px,
            is_rtl,
        );
        let w = para.min_bounds().width;
        out.push((para, highlights, w));
        start = best_end;
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn layout_all_lines<Link, P>(
    spans: &[RtlSpan<Link>],
    max_width: f32,
    base_font: Font,
    base_size: f32,
    line_height: text::LineHeight,
    paragraph_spacing: f32,
    lang_hint: Option<&str>,
) -> (Vec<VisualLine<Link, P>>, f32, f32)
where
    Link: Clone + PartialEq + 'static,
    P: text::Paragraph<Font = Font>,
{
    let safe_max_w = if max_width.is_finite() {
        (max_width - 4.0).max(24.0)
    } else {
        100_000.0
    };
    let line_height_px = line_height
        .to_absolute(Pixels(base_size))
        .0
        .max(base_size * 1.2);
    let paragraphs = split_spans_by_newline(spans);

    let mut visual_lines: Vec<VisualLine<Link, P>> = Vec::new();
    let mut y_cursor = 0.0_f32;
    let mut max_line_w = 0.0_f32;

    for (para_idx, para_spans) in paragraphs.iter().enumerate() {
        if para_idx > 0 && !visual_lines.is_empty() {
            y_cursor += paragraph_spacing;
        }

        if para_spans.is_empty() {
            let empty_h = (line_height_px * 0.5).max(6.0);
            visual_lines.push(VisualLine {
                paragraph: None,
                is_rtl: false,
                y: y_cursor,
                width: 0.0,
                height: empty_h,
                highlights: Vec::new(),
            });
            y_cursor += empty_h;
            continue;
        }

        let mut para_plain = String::new();
        for sp in para_spans {
            para_plain.push_str(&sp.text);
        }
        let is_rtl = detect_direction(&para_plain, lang_hint).is_rtl();

        let mut tokens = tokenize_paragraph(para_spans);
        if tokens.is_empty() {
            continue;
        }
        estimate_token_widths(
            para_spans,
            &mut tokens,
            base_font,
            base_size,
            line_height_px,
            is_rtl,
        );

        let mut idx = 0usize;
        while idx < tokens.len() {
            while idx < tokens.len() && tokens[idx].is_space {
                idx += 1;
            }
            if idx >= tokens.len() {
                break;
            }

            // Greedily gather estimated tokens that fit within safe_max_w.
            let line_start = idx;
            let mut line_end = idx;
            let mut est_acc = 0.0_f32;
            let mut pending_space_w = 0.0_f32;

            while line_end < tokens.len() {
                let tok = &tokens[line_end];
                if tok.is_space {
                    pending_space_w += tok.est_width;
                    line_end += 1;
                    continue;
                }
                if line_end == line_start || est_acc + pending_space_w + tok.est_width <= safe_max_w
                {
                    est_acc += pending_space_w + tok.est_width;
                    pending_space_w = 0.0;
                    line_end += 1;
                } else {
                    break;
                }
            }

            // Trim trailing spaces from candidate range.
            let mut trimmed_end = line_end;
            while trimmed_end > line_start && tokens[trimmed_end - 1].is_space {
                trimmed_end -= 1;
            }
            if trimmed_end == line_start {
                idx = line_end.max(idx + 1);
                continue;
            }

            // Verify exact rendered paragraph width <= safe_max_w (popping words if slightly over).
            let mut try_end = trimmed_end;
            let chosen: Option<(P, Vec<HighlightBox<Link>>, f32, usize)> = loop {
                let segs = merge_tokens_to_segments(&tokens[line_start..try_end]);
                let (para, highlights) = build_line_paragraph::<Link, P>(
                    para_spans,
                    &segs,
                    base_font,
                    base_size,
                    line_height,
                    line_height_px,
                    is_rtl,
                );
                let actual_w = para.min_bounds().width;

                if actual_w <= safe_max_w {
                    // Check once if the estimate was slightly conservative and the next word also fits.
                    let mut next_probe = try_end;
                    while next_probe < tokens.len() && tokens[next_probe].is_space {
                        next_probe += 1;
                    }
                    if try_end == trimmed_end
                        && next_probe < tokens.len()
                        && actual_w + tokens[next_probe].est_width <= safe_max_w + 4.0
                    {
                        let grown_end = next_probe + 1;
                        let grown_segs = merge_tokens_to_segments(&tokens[line_start..grown_end]);
                        let (grown_para, _) = build_line_paragraph::<Link, P>(
                            para_spans,
                            &grown_segs,
                            base_font,
                            base_size,
                            line_height,
                            line_height_px,
                            is_rtl,
                        );
                        if grown_para.min_bounds().width <= safe_max_w {
                            trimmed_end = grown_end;
                            try_end = grown_end;
                            continue;
                        }
                    }

                    break Some((para, highlights, actual_w, try_end));
                }

                // Too wide: find previous non-space token boundary.
                let mut prev_end = try_end - 1;
                while prev_end > line_start && tokens[prev_end - 1].is_space {
                    prev_end -= 1;
                }
                if prev_end <= line_start {
                    // Single unbroken token exceeds safe_max_w: grapheme-split it so nothing ever clips.
                    let pieces = split_oversized_token::<Link, P>(
                        para_spans,
                        &tokens[line_start],
                        safe_max_w,
                        base_font,
                        base_size,
                        line_height,
                        line_height_px,
                        is_rtl,
                    );
                    for (p, hl, w) in pieces {
                        let h = p.min_bounds().height.max(line_height_px);
                        max_line_w = max_line_w.max(w);
                        visual_lines.push(VisualLine {
                            paragraph: Some(p),
                            is_rtl,
                            y: y_cursor,
                            width: w,
                            height: h,
                            highlights: hl,
                        });
                        y_cursor += h;
                    }
                    idx = line_start + 1;
                    break None;
                }
                try_end = prev_end;
            };

            if let Some((para, highlights, actual_w, consumed_end)) = chosen {
                let h = para.min_bounds().height.max(line_height_px);
                max_line_w = max_line_w.max(actual_w);
                visual_lines.push(VisualLine {
                    paragraph: Some(para),
                    is_rtl,
                    y: y_cursor,
                    width: actual_w,
                    height: h,
                    highlights,
                });
                y_cursor += h;
                idx = consumed_end;
            }
        }
    }

    (visual_lines, y_cursor, max_line_w)
}

impl<Link, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for RtlRichText<'_, Link, Message, Theme, Renderer>
where
    Link: Clone + PartialEq + 'static,
    Renderer: text::Renderer<Font = Font>,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<WidgetState<Link, Renderer::Paragraph>>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(WidgetState::<Link, Renderer::Paragraph>::default())
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: Length::Shrink,
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree
            .state
            .downcast_mut::<WidgetState<Link, Renderer::Paragraph>>();
        let limits = limits.width(self.width).height(Length::Shrink);
        let max_w = limits.max().width;
        let max_width_q = if max_w.is_finite() {
            (max_w * 4.0).round() as i32
        } else {
            i32::MAX
        };
        let size_q = (self.size * 10.0).round() as i32;
        let lh_px = self.line_height.to_absolute(Pixels(self.size)).0;
        let line_height_q = (lh_px * 10.0).round() as i32;
        let paragraph_spacing_q = (self.paragraph_spacing * 10.0).round() as i32;

        let cache_valid = state.cache.as_ref().is_some_and(|c| {
            c.max_width_q == max_width_q
                && c.base_font == self.base_font
                && c.size_q == size_q
                && c.line_height_q == line_height_q
                && c.paragraph_spacing_q == paragraph_spacing_q
                && c.lang_hint == self.lang_hint
                && c.spans == self.spans
        });

        if !cache_valid {
            let (lines, total_height, max_line_width) = layout_all_lines::<Link, Renderer::Paragraph>(
                &self.spans,
                max_w,
                self.base_font,
                self.size,
                self.line_height,
                self.paragraph_spacing,
                self.lang_hint.as_deref(),
            );
            state.cache = Some(LayoutCache {
                spans: self.spans.clone(),
                max_width_q,
                base_font: self.base_font,
                size_q,
                line_height_q,
                paragraph_spacing_q,
                lang_hint: self.lang_hint.clone(),
                lines,
                total_height,
                max_line_width,
            });
        }

        let cache = state.cache.as_ref().expect("populated cache");
        let intrinsic = Size::new(
            match self.width {
                Length::Fill | Length::FillPortion(_) if max_w.is_finite() => max_w,
                _ => cache.max_line_width.min(max_w),
            },
            cache.total_height,
        );
        layout::Node::new(limits.resolve(self.width, Length::Shrink, intrinsic))
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let Some(on_link_click) = &self.on_link_click else {
            return;
        };
        let state = tree
            .state
            .downcast_mut::<WidgetState<Link, Renderer::Paragraph>>();
        let Some(cache) = state.cache.as_ref() else {
            return;
        };

        let bounds = layout.bounds();
        let prev_hover = state.hovered_link;
        state.hovered_link = None;

        if let Some(pos) = cursor.position_in(bounds) {
            for (li, line) in cache.lines.iter().enumerate() {
                if pos.y < line.y || pos.y > line.y + line.height {
                    continue;
                }
                let line_x = if line.is_rtl {
                    (bounds.width - line.width).max(0.0)
                } else {
                    0.0
                };
                for (hi, hl) in line.highlights.iter().enumerate() {
                    if hl.link.is_none() {
                        continue;
                    }
                    let x0 = line_x + hl.x - hl.padding.left;
                    let x1 = line_x + hl.x + hl.width + hl.padding.right;
                    if pos.x >= x0 && pos.x <= x1 {
                        state.hovered_link = Some((li, hi));
                        break;
                    }
                }
            }
        }

        if prev_hover != state.hovered_link {
            shell.request_redraw();
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if state.hovered_link.is_some() {
                    state.pressed_link = state.hovered_link;
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some((li, hi)) = state.pressed_link.take()
                    && state.hovered_link == Some((li, hi))
                    && let Some(link) = cache
                        .lines
                        .get(li)
                        .and_then(|l| l.highlights.get(hi))
                        .and_then(|h| h.link.clone())
                {
                    shell.publish(on_link_click(link));
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }
        let state = tree
            .state
            .downcast_ref::<WidgetState<Link, Renderer::Paragraph>>();
        let Some(cache) = state.cache.as_ref() else {
            return;
        };

        for (li, line) in cache.lines.iter().enumerate() {
            let line_y = bounds.y + line.y;
            if line_y + line.height < viewport.y || line_y > viewport.y + viewport.height {
                continue;
            }
            let Some(paragraph) = line.paragraph.as_ref() else {
                continue;
            };

            let line_x = if line.is_rtl {
                bounds.x + (bounds.width - line.width).max(0.0)
            } else {
                bounds.x
            };

            for (hi, hl) in line.highlights.iter().enumerate() {
                let is_hovered =
                    self.on_link_click.is_some() && state.hovered_link == Some((li, hi));

                if hl.background.is_some() || hl.border_color.is_some() {
                    let rect = Rectangle::new(
                        Point::new(
                            (line_x + hl.x - hl.padding.left).max(bounds.x),
                            line_y + hl.y_offset - hl.padding.top,
                        ),
                        Size::new(
                            (hl.width + hl.padding.x()).min(bounds.width),
                            hl.height + hl.padding.y(),
                        ),
                    );
                    if let Some(clipped) = rect.intersection(viewport) {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: clipped,
                                border: Border {
                                    color: hl.border_color.unwrap_or(Color::TRANSPARENT),
                                    width: if hl.border_color.is_some() { 1.0 } else { 0.0 },
                                    radius: Radius::from(hl.border_radius),
                                },
                                ..Default::default()
                            },
                            Background::Color(hl.background.unwrap_or(Color::TRANSPARENT)),
                        );
                    }
                }

                if hl.underline || is_hovered {
                    let ul_y = line_y + hl.y_offset + hl.height - 1.0;
                    let rect =
                        Rectangle::new(Point::new(line_x + hl.x, ul_y), Size::new(hl.width, 1.0));
                    if let Some(clipped) = rect.intersection(viewport) {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: clipped,
                                ..Default::default()
                            },
                            Background::Color(hl.color),
                        );
                    }
                }
            }

            renderer.fill_paragraph(
                paragraph,
                Point::new(line_x, line_y),
                self.default_color,
                *viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree
            .state
            .downcast_ref::<WidgetState<Link, Renderer::Paragraph>>();
        if self.on_link_click.is_some() && state.hovered_link.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }
}

impl<'a, Link, Message, Theme, Renderer> From<RtlRichText<'a, Link, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Link: Clone + PartialEq + 'static,
    Message: 'a,
    Theme: 'a,
    Renderer: text::Renderer<Font = Font> + 'a,
{
    fn from(w: RtlRichText<'a, Link, Message, Theme, Renderer>) -> Self {
        Element::new(w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{bundled_fonts, font_for_ui, palette_for};
    use iced::font::Weight;
    use langhian_core::{TextDirection, UiThemeMode, parse_inline_spans};

    fn ensure_bundled_fonts_loaded() {
        let mut fs = iced_text::font_system()
            .write()
            .expect("lock iced font system");
        for bytes in bundled_fonts() {
            fs.load_font(std::borrow::Cow::Borrowed(bytes));
        }
    }

    fn sample_persian_mixed_spans() -> Vec<RtlSpan<()>> {
        let sample = "فری‌روتینگ (Freerouting) روی این برد ویا قرار می‌دهد (۴۰ ویا در یک اجرای نمونه). سپس مرحله پاکسازی آن‌ها را حذف می‌کند؛ زیرا DRC کی‌کاد هر کدام را به عنوان `items_not_allowed` علامت‌گذاری می‌کند.\nریشه‌ی مشکل: حائل لبه‌ی این برد با فرمت قدیمی KiCad 5 است. وقتی برد با فرمت KiCad 10 دوباره ذخیره می‌شود، کی‌کاد دیگر آن را به عنوان یک حلقه در اطراف لبه رفتار نمی‌کند. من این را تست کردم: DRC کی‌کاد روی برد اصلی متخصص کاملاً تمیز است و تنها تغییر، ذخیره‌سازی مجدد آن با دستور `kicad-cli pcb upgrade` بود. پس از آن، ۱۶۰ ویا از مجموع ۱۶۹ ویا دچار خطا می‌شوند.\nمقیاس در تمام ۱۶ اجرای این برد: ۶۷۸ ویا از مجموع ۶۷۸ ویا حذف شده‌اند (۱۰۰٪)، ۲۶۲۱ مسیر معلق (dangling tracks) پاک شده‌اند، و حدود ۲۷ اتصال مسیریابی‌نشده‌ی بیشتر در هر اجرا ایجاد شده است (تقریباً ۸ امتیاز پوشش). هیچ برد دیگری تحت تأثیر قرار نگرفته است.\nمقایسه‌ی \"Expert@120s\" روی این برد نیز نامعتبر است، زیرا چینشِ متخصص نیز ۰ ویا دریافت می‌کند.\nپیشنهاد:\nهنگامی که بردی وارد می‌شود، آن را بارگذاری، ذخیره، دوباره بارگذاری کنید و مناطق (zones) و DRC را مقایسه کنید. اگر چیزی تغییر کرد، آن را تعمیر کنید یا از پذیرش آن خودداری کنید.";

        let base_font = font_for_ui(TextDirection::Rtl, Weight::Normal);
        let p = palette_for(UiThemeMode::Dark);
        parse_inline_spans(sample)
            .into_iter()
            .map(|part| {
                if part.code {
                    RtlSpan {
                        text: part.text,
                        font: Font::MONOSPACE,
                        size: Some(12.8),
                        color: p.accent_text,
                        background: Some(p.bg_elevated),
                        border_color: Some(p.border_subtle),
                        border_radius: 4.0,
                        padding: Padding {
                            top: 0.0,
                            right: 1.0,
                            bottom: 0.0,
                            left: 1.0,
                        },
                        underline: false,
                        is_code: true,
                        link: None,
                    }
                } else {
                    RtlSpan::plain(part.text, base_font, p.text_primary)
                }
            })
            .collect()
    }

    #[test]
    fn mixed_persian_english_lines_never_exceed_container_width_at_any_modal_size() {
        ensure_bundled_fonts_loaded();
        let spans = sample_persian_mixed_spans();
        let base_font = font_for_ui(TextDirection::Rtl, Weight::Normal);
        type Para = <iced::Renderer as text::Renderer>::Paragraph;

        for &width in &[380.0_f32, 460.0, 500.0, 540.0, 620.0, 760.0, 920.0] {
            let (lines, total_h, max_w) = layout_all_lines::<(), Para>(
                &spans,
                width,
                base_font,
                14.5,
                text::LineHeight::Relative(1.68),
                6.0,
                Some("fa"),
            );
            assert!(!lines.is_empty(), "expected wrapped lines at width {width}");
            assert!(total_h > 100.0, "expected positive height at width {width}");
            assert!(
                max_w <= width,
                "max line width {max_w:.2} exceeded container width {width:.2}!"
            );
            for (i, line) in lines.iter().enumerate() {
                assert!(
                    line.width <= width,
                    "line {i} width {:.2} exceeded container width {width:.2}",
                    line.width
                );
                assert!(
                    line.is_rtl,
                    "expected Persian line {i} to preserve RTL direction"
                );
                let line_x = (width - line.width).max(0.0);
                assert!(
                    line_x >= 0.0 && line_x + line.width <= width + 0.01,
                    "line {i} positioned out of bounds: x={line_x:.2}, w={:.2}, container={width:.2}",
                    line.width
                );
            }
        }
    }

    #[test]
    fn oversized_unbroken_code_identifier_wraps_without_overflow() {
        ensure_bundled_fonts_loaded();
        let p = palette_for(UiThemeMode::Dark);
        let spans = vec![RtlSpan {
            text: "super_extremely_long_identifier_without_any_spaces_or_breaks_1234567890"
                .to_string(),
            font: Font::MONOSPACE,
            size: Some(12.8),
            color: p.accent_text,
            background: Some(p.bg_elevated),
            border_color: None,
            border_radius: 4.0,
            padding: Padding::ZERO,
            underline: false,
            is_code: true,
            link: None,
        }];
        let base_font = font_for_ui(TextDirection::Rtl, Weight::Normal);
        type Para = <iced::Renderer as text::Renderer>::Paragraph;

        let (lines, _, max_w) = layout_all_lines::<(), Para>(
            &spans,
            240.0,
            base_font,
            14.5,
            text::LineHeight::Relative(1.68),
            6.0,
            Some("fa"),
        );
        assert!(
            lines.len() >= 2,
            "expected long identifier to wrap into multiple lines"
        );
        assert!(max_w <= 240.0, "max_w={max_w:.2} exceeded 240.0");
    }

    #[test]
    fn rtl_highlight_box_stays_within_line_bounds_for_code_and_persian_vocab() {
        ensure_bundled_fonts_loaded();
        let p = palette_for(UiThemeMode::Dark);
        let base_font = font_for_ui(TextDirection::Rtl, Weight::Normal);
        let spans = vec![
            RtlSpan::plain("تغییر با دستور ", base_font, p.text_primary),
            RtlSpan {
                text: "kicad-cli pcb upgrade".to_string(),
                font: Font::MONOSPACE,
                size: Some(12.8),
                color: p.accent_text,
                background: Some(p.bg_elevated),
                border_color: Some(p.border_subtle),
                border_radius: 4.0,
                padding: Padding {
                    top: 0.0,
                    right: 3.0,
                    bottom: 0.0,
                    left: 3.0,
                },
                underline: false,
                is_code: true,
                link: None,
            },
            RtlSpan::plain(" انجام شد و ", base_font, p.text_primary),
            RtlSpan {
                text: "ذخیره‌سازی".to_string(),
                font: base_font,
                size: None,
                color: p.vocab_highlight_text,
                background: Some(p.vocab_highlight_bg),
                border_color: None,
                border_radius: 3.0,
                padding: Padding {
                    top: 0.0,
                    right: 2.0,
                    bottom: 0.0,
                    left: 2.0,
                },
                underline: true,
                is_code: false,
                link: Some(1usize),
            },
            RtlSpan::plain(" کامل گردید.", base_font, p.text_primary),
        ];
        type Para = <iced::Renderer as text::Renderer>::Paragraph;
        let (lines, _, _) = layout_all_lines::<usize, Para>(
            &spans,
            520.0,
            base_font,
            14.5,
            text::LineHeight::Relative(1.68),
            7.0,
            Some("fa"),
        );
        let total_hl: usize = lines.iter().map(|l| l.highlights.len()).sum();
        assert!(
            total_hl >= 2,
            "expected highlights for code pill and Persian vocab"
        );
        for line in &lines {
            for hl in &line.highlights {
                assert!(
                    hl.x >= -0.5 && hl.x + hl.width <= line.width + 1.0,
                    "highlight {:?} out of line width {:.2}",
                    (hl.x, hl.width),
                    line.width
                );
            }
        }
    }
}
