//! Lightweight virtualized table widget built directly on `egui::ScrollArea::show_rows`,
//! replacing `egui_extras::TableBuilder` with zero external crate overhead while preserving
//! exact fixed-column + remainder sizing, zebra striping (`row_index % 2 == 0`), and rigid overscroll compatibility.

use eframe::egui::{self, CornerRadius, Layout, Rect, Sense, UiBuilder, Vec2};

#[derive(Debug, Clone, Copy)]
pub enum ColWidth {
    Exact(f32),
    Remainder { min: f32 },
}

pub struct VirtualTable<'a> {
    id_salt: &'a str,
    columns: &'a [ColWidth],
    col_spacing: f32,
    header_h: f32,
    row_h: f32,
    max_scroll_h: f32,
    striped: bool,
    vertical_scroll_offset: Option<f32>,
}

impl<'a> VirtualTable<'a> {
    pub fn new(id_salt: &'a str, columns: &'a [ColWidth]) -> Self {
        Self {
            id_salt,
            columns,
            col_spacing: 8.0,
            header_h: 24.0,
            row_h: 30.0,
            max_scroll_h: 300.0,
            striped: true,
            vertical_scroll_offset: None,
        }
    }

    pub fn header_height(mut self, h: f32) -> Self {
        self.header_h = h;
        self
    }

    pub fn row_height(mut self, h: f32) -> Self {
        self.row_h = h;
        self
    }

    pub fn max_scroll_height(mut self, h: f32) -> Self {
        self.max_scroll_h = h;
        self
    }

    pub fn vertical_scroll_offset(mut self, off: Option<f32>) -> Self {
        self.vertical_scroll_offset = off;
        self
    }

    fn resolve_widths(&self, avail_w: f32) -> (Vec<f32>, f32) {
        let gap_total = self.col_spacing * self.columns.len().saturating_sub(1) as f32;
        let mut fixed_sum = 0.0_f32;
        let mut rem_count = 0usize;
        for col in self.columns {
            match *col {
                ColWidth::Exact(w) => fixed_sum += w,
                ColWidth::Remainder { .. } => rem_count += 1,
            }
        }
        let rem_pool = (avail_w - fixed_sum - gap_total).max(0.0);
        let rem_each = if rem_count > 0 {
            (rem_pool / rem_count as f32).floor()
        } else {
            0.0
        };
        let widths: Vec<f32> = self
            .columns
            .iter()
            .map(|c| match *c {
                ColWidth::Exact(w) => w,
                ColWidth::Remainder { min } => rem_each.max(min),
            })
            .collect();
        let total_w: f32 = widths.iter().sum::<f32>() + gap_total;
        (widths, total_w)
    }

    pub fn show(
        self,
        ui: &mut egui::Ui,
        total_rows: usize,
        mut header_fn: impl FnMut(usize, &mut egui::Ui),
        mut row_fn: impl FnMut(&mut TableRowUi<'_, '_>),
    ) -> (
        egui::scroll_area::ScrollAreaOutput<()>,
        (egui::layers::ShapeIdx, egui::layers::ShapeIdx),
    ) {
        // Reserve exact scrollbar channel width so header & rows align cleanly inside
        // `ScrollArea::vertical()` without overflowing the outer horizontal ScrollArea.
        let scrollbar_gutter = ui.spacing().scroll.allocated_width().ceil();
        let full_w = ui.available_width().floor().max(120.0);
        let content_w = (full_w - scrollbar_gutter).max(120.0);
        let (widths, cols_w) = self.resolve_widths(content_w);
        let row_w = cols_w.max(content_w);
        let spacing = self.col_spacing;

        // Set vertical spacing BEFORE `show_rows` so egui computes exact `row_h` stride
        // (zero phantom gap at the bottom of the scroll viewport).
        let prev_spacing_y = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;

        // 1. Fixed header strip outside the vertical ScrollArea
        let (hdr_rect, _) =
            ui.allocate_exact_size(Vec2::new(row_w, self.header_h), Sense::hover());
        let mut cx = hdr_rect.left();
        for (col_idx, &w) in widths.iter().enumerate() {
            let cell_rect = Rect::from_min_size(
                egui::pos2(cx, hdr_rect.top()),
                Vec2::new(w, self.header_h),
            );
            let mut cell_ui = ui.new_child(
                UiBuilder::new()
                    .id_salt(("hdr_col", col_idx))
                    .max_rect(cell_rect)
                    .layout(Layout::left_to_right(egui::Align::Center)),
            );
            cell_ui.set_clip_rect(cell_ui.clip_rect().intersect(cell_rect));
            header_fn(col_idx, &mut cell_ui);
            cx += w + spacing;
        }

        // 2. Virtualized vertical ScrollArea body filling the full allocated height
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(self.id_salt)
            .min_scrolled_height(self.max_scroll_h)
            .max_height(self.max_scroll_h)
            .auto_shrink([false, false]);
        if let Some(off) = self.vertical_scroll_offset {
            scroll = scroll.vertical_scroll_offset(off);
        }
        let stripe_fill = ui.visuals().faint_bg_color;
        let striped = self.striped;
        let row_h = self.row_h;
        let ctx = ui.ctx().clone();
        let layer_id = ui.layer_id();
        let next_idx = || {
            ctx.graphics(|g| {
                g.get(layer_id)
                    .map(|pl| pl.next_idx())
                    .unwrap_or(egui::layers::ShapeIdx(0))
            })
        };
        let body_start = next_idx();

        let out = scroll.show_rows(ui, row_h, total_rows, |ui, row_range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for row_idx in row_range {
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                if striped && row_idx % 2 == 0 {
                    ui.painter()
                        .rect_filled(row_rect, CornerRadius::ZERO, stripe_fill);
                }
                let mut r_ui = TableRowUi {
                    ui,
                    row_idx,
                    row_rect,
                    widths: &widths,
                    spacing,
                    next_col: 0,
                    cur_x: row_rect.left(),
                };
                row_fn(&mut r_ui);
            }
        });
        let body_end = next_idx();
        ui.spacing_mut().item_spacing.y = prev_spacing_y;
        (out, (body_start, body_end))
    }
}

pub struct TableRowUi<'ui, 'w> {
    ui: &'ui mut egui::Ui,
    row_idx: usize,
    row_rect: Rect,
    widths: &'w [f32],
    spacing: f32,
    next_col: usize,
    cur_x: f32,
}

impl TableRowUi<'_, '_> {
    pub fn index(&self) -> usize {
        self.row_idx
    }

    pub fn col(&mut self, add_contents: impl FnOnce(&mut egui::Ui)) {
        let Some(&w) = self.widths.get(self.next_col) else {
            return;
        };
        let cell_rect = Rect::from_min_size(
            egui::pos2(self.cur_x, self.row_rect.top()),
            Vec2::new(w, self.row_rect.height()),
        );
        let mut cell_ui = self.ui.new_child(
            UiBuilder::new()
                .id_salt(("cell", self.row_idx, self.next_col))
                .max_rect(cell_rect)
                .layout(Layout::left_to_right(egui::Align::Center)),
        );
        cell_ui.set_clip_rect(cell_ui.clip_rect().intersect(cell_rect));
        add_contents(&mut cell_ui);
        self.cur_x += w + self.spacing;
        self.next_col += 1;
    }
}
