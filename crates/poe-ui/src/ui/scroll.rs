//! Smooth kinetic scrolling (`ScrollFeel`), rigid overscroll translation, and panel cross-dissolve (`PanelDissolve`).

use super::*;

/// Smooth 165ms optical cross-dissolve ("diffusion") for stationary detail panes when switching
/// tracked items (`Goals`), stash tabs (`Stash & Bag`), or economy snapshots (`Snapshots`).
/// Outer card frames stay 100% solid and stationary (zero hopping or layout jolts) while the
/// previous content smoothly diffuses out as the new content blooms in.
#[derive(Debug, Clone)]
pub(super) struct PanelDissolve<K: PartialEq> {
    start: Instant,
    last_key: Option<K>,
    /// Previous item's inner content shapes + card slot index, dissolved out (`alpha: 1 -> 0`).
    outgoing: Vec<(usize, egui::epaint::ClippedShape)>,
    /// Latest full-opacity snapshot of the current item, ready to become `outgoing` on switch.
    last_snapshot: Vec<(usize, egui::epaint::ClippedShape)>,
    /// Screen dimensions when `last_snapshot` was captured (clears ghosts on resize/maximize).
    last_screen: Vec2,
    /// Timestamp of last steady-state snapshot capture (throttles steady-state cloning to 4 Hz).
    last_capture_at: Option<Instant>,
}

impl<K: PartialEq> Default for PanelDissolve<K> {
    fn default() -> Self {
        Self {
            start: Instant::now() - Duration::from_secs(1),
            last_key: None,
            outgoing: Vec::new(),
            last_snapshot: Vec::new(),
            last_screen: Vec2::ZERO,
            last_capture_at: None,
        }
    }
}

impl<K: PartialEq> PanelDissolve<K> {
    pub(super) const DURATION_SECS: f32 = 0.24;

    /// Records the active key and begins a staged 240ms dissolve strictly when switching from a
    /// previously displayed item/tab/snapshot to a different one.
    pub(super) fn sync_key(&mut self, key: K) {
        match &self.last_key {
            Some(prev) if *prev == key => {}
            Some(_) => {
                self.outgoing = std::mem::take(&mut self.last_snapshot);
                self.last_capture_at = None;
                self.start = Instant::now();
                self.last_key = Some(key);
            }
            None => {
                self.last_capture_at = None;
                self.last_key = Some(key);
            }
        }
    }

    pub(super) fn clear_snapshot(&mut self) {
        self.outgoing.clear();
        self.last_snapshot.clear();
        self.last_capture_at = None;
    }

    pub(super) fn progress(&self) -> f32 {
        (self.start.elapsed().as_secs_f32() / Self::DURATION_SECS).clamp(0.0, 1.0)
    }

    /// Smooth 0 -> 1 blend factor for melting a newly clicked card's blue hover border into gold.
    pub(super) fn selection_blend(&self, ctx: &egui::Context) -> f32 {
        let t = self.progress();
        if t < 1.0 {
            ctx.request_repaint();
            1.0 - (1.0 - t).powi(3)
        } else {
            1.0
        }
    }

    /// Staged exhale -> brief ~4-frame breath -> velvety cubic ease-out bloom curves:
    /// old content clears smoothly (`0..100ms`) before new content peaks (`62..240ms`), avoiding
    /// harsh 50/50 text collision while keeping stationary card frames rock-solid.
    pub(super) fn dissolve_alphas(t: f32) -> (f32, f32) {
        let t = t.clamp(0.0, 1.0);
        let out_u = (1.0 - t / 0.42).clamp(0.0, 1.0);
        let out_alpha = out_u * out_u;
        let in_u = ((t - 0.26) / 0.74).clamp(0.0, 1.0);
        let in_alpha = 1.0 - (1.0 - in_u).powi(3);
        (out_alpha, in_alpha)
    }

    /// Captures full-opacity content snapshots and applies the staged dissolve across each
    /// `(start_idx, end_idx, clip_rect)` card content slot.
    pub(super) fn apply(
        &mut self,
        ctx: &egui::Context,
        layer_id: egui::LayerId,
        slots: &[(egui::layers::ShapeIdx, egui::layers::ShapeIdx, egui::Rect)],
    ) {
        let screen = ctx.screen_rect().size();
        if self.last_screen != Vec2::ZERO && (screen - self.last_screen).length() > 4.0 {
            self.outgoing.clear();
            self.last_capture_at = None;
        }
        self.last_screen = screen;

        let capture_slots =
            |pl: &egui::layers::PaintList, dst: &mut Vec<(usize, egui::epaint::ClippedShape)>| {
                dst.clear();
                let max_end = slots.iter().map(|&(_, e, _)| e.0).max().unwrap_or(0);
                let min_start = slots.iter().map(|&(s, _, _)| s.0).min().unwrap_or(0);
                if max_end <= min_start {
                    return;
                }
                for (idx, cs) in pl.all_entries().enumerate().skip(min_start) {
                    if idx >= max_end {
                        break;
                    }
                    for (slot_idx, &(start, end, _)) in slots.iter().enumerate() {
                        if idx >= start.0 && idx < end.0 {
                            dst.push((slot_idx, cs.clone()));
                        }
                    }
                }
            };

        let t = self.progress();
        if t >= 1.0 {
            self.outgoing.clear();
            let scrolling_or_dragging = ctx.input(|i| {
                i.pointer.any_down()
                    || i.raw_scroll_delta.length_sq() > 0.1
                    || i.smooth_scroll_delta.length_sq() > 0.1
            });
            let needs_capture = self.last_snapshot.is_empty()
                || (!scrolling_or_dragging
                    && self
                        .last_capture_at
                        .is_none_or(|ts| ts.elapsed() >= Duration::from_millis(2000)));
            if needs_capture {
                ctx.graphics(|g| {
                    if let Some(pl) = g.get(layer_id) {
                        capture_slots(pl, &mut self.last_snapshot);
                    }
                });
                self.last_capture_at = Some(Instant::now());
            }
            return;
        }

        ctx.request_repaint();

        // Capture full-opacity snapshot of the incoming item once before fading it, so rapid
        // back-to-back clicks (A -> B -> C within 50ms) dissolve cleanly from B -> C!
        if self.last_snapshot.is_empty() {
            ctx.graphics(|g| {
                if let Some(pl) = g.get(layer_id) {
                    capture_slots(pl, &mut self.last_snapshot);
                }
            });
            self.last_capture_at = Some(Instant::now());
        }

        let (out_alpha, in_alpha) = Self::dissolve_alphas(t);

        ctx.graphics_mut(|g| {
            if let Some(pl) = g.get_mut(layer_id) {
                if in_alpha < 0.995 {
                    for &(start, end, _) in slots {
                        for idx in start.0..end.0 {
                            pl.mutate_shape(egui::layers::ShapeIdx(idx), |cs| {
                                multiply_shape_opacity(&mut cs.shape, in_alpha);
                            });
                        }
                    }
                }

                if out_alpha > 0.01 && !self.outgoing.is_empty() {
                    for (slot_idx, orig) in &self.outgoing {
                        let Some(&(_, _, slot_clip)) = slots.get(*slot_idx) else {
                            continue;
                        };
                        let clip = orig.clip_rect.intersect(slot_clip);
                        if clip.is_positive() {
                            let mut shape = orig.shape.clone();
                            multiply_shape_opacity(&mut shape, out_alpha);
                            pl.add(clip, shape);
                        }
                    }
                }
            }
        });
    }
}

pub(super) fn next_shape_idx(ctx: &egui::Context, layer_id: egui::LayerId) -> egui::layers::ShapeIdx {
    ctx.graphics(|g| {
        g.get(layer_id)
            .map(|pl| pl.next_idx())
            .unwrap_or(egui::layers::ShapeIdx(0))
    })
}


#[derive(Debug, Clone)]
pub(super) struct ScrollFeel {
    pub(super) last_rect: egui::Rect,
    pub(super) offset_y: f32,
    pub(super) target_y: f32,
    pub(super) max_y: f32,
    /// Target overscroll tension in `-1.0..=1.0` (`+` = pulling down past top, `-` = pulling up past bottom).
    pub(super) stretch_target: f32,
    /// Critically-damped smoothed overscroll stretch chasing `stretch_target` (C1 continuous in & out).
    pub(super) stretch: f32,
    /// Buffered arrival momentum when a fast flick overshoots a boundary while `offset_y` is still gliding there.
    pub(super) pending_impact: f32,
    pub(super) start_shape_idx: egui::layers::ShapeIdx,
    pub(super) initialized: bool,
}

impl Default for ScrollFeel {
    fn default() -> Self {
        Self {
            last_rect: egui::Rect::NOTHING,
            offset_y: 0.0,
            target_y: 0.0,
            max_y: 0.0,
            stretch_target: 0.0,
            stretch: 0.0,
            pending_impact: 0.0,
            start_shape_idx: egui::layers::ShapeIdx(0),
            initialized: false,
        }
    }
}

/// Rigid uniform post-paint rubber-band Y-translation (`dy` px) for scroll-body shapes.
/// Moves EVERY shape inside the scroll body together with its own `clip_rect` by the EXACT same
/// offset so row backgrounds, colored tab strips, icons, text, checkboxes, and 7d sparklines
/// stay 100% pixel-locked with zero detachment, zero internal clipping, and zero header/scrollbar drift.
pub(super) fn apply_rigid_overscroll_y(
    ctx: &egui::Context,
    layer_id: egui::LayerId,
    start_idx: egui::layers::ShapeIdx,
    content_clip: egui::Rect,
    dy: f32,
) {
    if dy.abs() <= 0.05 {
        return;
    }
    let clip_margin = ctx.style().visuals.clip_rect_margin + 1.5;
    let delta = Vec2::new(0.0, dy);
    ctx.graphics_mut(|g| {
        if let Some(pl) = g.get_mut(layer_id) {
            let end_idx = pl.next_idx().0;
            for idx in start_idx.0..end_idx {
                pl.mutate_shape(egui::layers::ShapeIdx(idx), |cs| {
                    // Every scroll-body shape (including TableBuilder striped row backgrounds and
                    // per-row painter_at strips) has its vertical clip_rect bounded within
                    // `content_clip.y_range() +/- clip_rect_margin`, whereas table headers sit
                    // above `content_clip.min.y` and ScrollArea's scrollbar uses the outer card's
                    // taller clip_rect.
                    let in_body_y = cs.clip_rect.min.y >= content_clip.min.y - clip_margin
                        && cs.clip_rect.max.y <= content_clip.max.y + clip_margin
                        && cs.clip_rect.max.y > content_clip.min.y + 0.5
                        && cs.clip_rect.min.y < content_clip.max.y - 0.5;
                    if !in_body_y {
                        return;
                    }
                    // Defensive guard in case a scrollbar ever shares the exact vertical clip rect
                    let vr = cs.shape.visual_bounding_rect();
                    if matches!(cs.shape, egui::Shape::Rect(_))
                        && vr.is_finite()
                        && vr.min.x >= content_clip.max.x - 10.0
                        && vr.width() <= 14.0
                        && vr.height() >= 20.0
                    {
                        return;
                    }
                    let y_bounds = egui::Rect::from_min_max(
                        egui::pos2(cs.clip_rect.min.x, content_clip.min.y),
                        egui::pos2(cs.clip_rect.max.x, content_clip.max.y),
                    );
                    cs.shape.translate(delta);
                    cs.clip_rect = cs.clip_rect.translate(delta).intersect(y_bounds);
                });
            }
        }
    });
}

impl ScrollFeel {
    pub(super) fn begin(&mut self, ctx: &egui::Context, layer_id: egui::LayerId) -> Option<f32> {
        self.start_shape_idx = ctx.graphics(|g| {
            g.get(layer_id)
                .map(|pl| pl.next_idx())
                .unwrap_or(egui::layers::ShapeIdx(0))
        });

        // Non-scrollable viewports (everything already fits cleanly): never scroll, stretch, or override offset!
        if !self.initialized || self.max_y <= 1.0 {
            self.offset_y = 0.0;
            self.target_y = 0.0;
            self.stretch_target = 0.0;
            self.stretch = 0.0;
            self.pending_impact = 0.0;
            return None;
        }

        let (hover_pos, raw_dy, pointer_down, dt) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.raw_scroll_delta.y,
                i.pointer.any_down(),
                // Cap dt to 33ms so waking from 0%-CPU idle never produces a harsh first-frame jump
                i.stable_dt.clamp(0.001, 0.033),
            )
        });

        let hovered = hover_pos.is_some_and(|p| self.last_rect.contains(p));
        let mut animating = false;

        if !pointer_down && hovered {
            // Always clear egui's multi-frame smooth_scroll_delta while hovered so ScrollArea never
            // double-scrolls or fights ScrollFeel's own smooth offset on frames after a fast flick!
            ctx.input_mut(|i| i.smooth_scroll_delta.y = 0.0);

            if raw_dy.abs() > 0.01 {
                let unclamped = self.target_y - raw_dy;
                self.target_y = unclamped.clamp(0.0, self.max_y);

                let at_top = self.offset_y <= 2.0 && raw_dy > 0.0;
                let at_bot = self.offset_y >= self.max_y - 2.0 && raw_dy < 0.0;

                if at_top || at_bot {
                    // Asymptotic rubber-band resistance: scrolling really fast saturates smoothly
                    // toward +/-1.0 instead of slamming or jerking!
                    let dir = if raw_dy > 0.0 { 1.0_f32 } else { -1.0_f32 };
                    let headroom = (1.0 - self.stretch_target.abs()).max(0.04);
                    let impulse = (raw_dy.abs() / 170.0).clamp(0.03, 0.28) * headroom;
                    self.stretch_target = (self.stretch_target + dir * impulse).clamp(-1.0, 1.0);
                    self.pending_impact = 0.0;
                } else if unclamped < -1.0 {
                    // Fast upward flick while still approaching top: buffer soft arrival impact (no teleport!)
                    let excess = ((-unclamped) / 240.0).clamp(0.08, 0.55);
                    self.pending_impact = self.pending_impact.max(excess);
                } else if unclamped > self.max_y + 1.0 {
                    // Fast downward flick while still approaching bottom: buffer soft arrival impact (no teleport!)
                    let excess = ((unclamped - self.max_y) / 240.0).clamp(0.08, 0.55);
                    self.pending_impact = self.pending_impact.min(-excess);
                } else {
                    // Reversing/scrolling freely inside bounds: smoothly bleed any residual tension
                    self.stretch_target *= 0.25;
                    self.pending_impact = 0.0;
                }
                animating = true;
            }
        }

        // Tight, smooth scroll travel (zero runaway inertia, zero teleport)
        if !pointer_down {
            let diff = self.target_y - self.offset_y;
            if diff.abs() > 0.25 {
                let alpha = 1.0 - (-dt / 0.030).exp();
                self.offset_y = (self.offset_y + diff * alpha).clamp(0.0, self.max_y);
                animating = true;
            } else if diff.abs() > 0.0 {
                self.offset_y = self.target_y;
            }

            // Release buffered fast-flick energy softly once offset_y actually arrives at the edge
            let arrived_at_edge = (self.pending_impact > 0.01 && self.offset_y <= 2.0)
                || (self.pending_impact < -0.01 && self.offset_y >= self.max_y - 2.0);
            if arrived_at_edge {
                let headroom = (1.0 - self.stretch_target.abs()).max(0.04);
                self.stretch_target =
                    (self.stretch_target + self.pending_impact * headroom).clamp(-1.0, 1.0);
                self.pending_impact = 0.0;
                animating = true;
            }
        }

        // Two-stage critically-damped elastic stretch (C1 smooth ramp-in AND smooth spring-back)
        if self.stretch_target.abs() > 0.001 {
            self.stretch_target *= (-dt / 0.068).exp();
            if self.stretch_target.abs() <= 0.001 {
                self.stretch_target = 0.0;
            }
        }
        if (self.stretch_target - self.stretch).abs() > 0.001 || self.stretch.abs() > 0.001 {
            let tau = if self.stretch_target.abs() > self.stretch.abs() {
                0.034
            } else {
                0.095
            };
            let alpha = 1.0 - (-dt / tau).exp();
            self.stretch += (self.stretch_target - self.stretch) * alpha;
            if self.stretch.abs() <= 0.002 && self.stretch_target == 0.0 {
                self.stretch = 0.0;
            } else {
                animating = true;
            }
        }

        if animating {
            ctx.request_repaint();
        }

        (!pointer_down && (animating || hovered)).then_some(self.offset_y)
    }

    pub(super) fn end<R>(
        &mut self,
        ctx: &egui::Context,
        out: &egui::scroll_area::ScrollAreaOutput<R>,
        painter: &egui::Painter,
    ) {
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        self.last_rect = out.inner_rect;
        self.max_y = (out.content_size.y - out.inner_rect.height()).max(0.0);

        if self.max_y <= 1.0 {
            self.offset_y = 0.0;
            self.target_y = 0.0;
            self.stretch_target = 0.0;
            self.stretch = 0.0;
            self.pending_impact = 0.0;
            self.initialized = true;
            return;
        }

        if !self.initialized || pointer_down {
            self.offset_y = out.state.offset.y.clamp(0.0, self.max_y);
            self.target_y = self.offset_y;
            self.stretch_target = 0.0;
            self.stretch = 0.0;
            self.pending_impact = 0.0;
            self.initialized = true;
        } else {
            self.target_y = self.target_y.clamp(0.0, self.max_y);
            self.offset_y = self.offset_y.clamp(0.0, self.max_y);
        }

        // Pure post-paint rigid rubber-band overscroll + subtle translucent edge tension glow:
        // Moves every row background, colored tab strip, icon, text, checkbox, and sparkline
        // together with its clip_rect by the exact same dy (zero detachment, zero layout reflow!).
        let intensity = self.stretch.abs();
        if intensity > 0.002 && out.inner_rect.width() > 20.0 && out.inner_rect.height() > 20.0 {
            let layer_id = painter.layer_id();
            let content_clip = out.inner_rect;
            let dy = self.stretch * 14.0;
            apply_rigid_overscroll_y(ctx, layer_id, self.start_shape_idx, content_clip, dy);

            let alpha = (intensity * 85.0).clamp(0.0, 85.0) as u8;
            let glow = Color32::from_rgba_unmultiplied(212, 169, 91, alpha);
            let h = 1.5 + 2.0 * intensity;
            let edge_rect = if self.stretch > 0.0 {
                egui::Rect::from_min_size(content_clip.min, Vec2::new(content_clip.width(), h))
            } else {
                egui::Rect::from_min_size(
                    egui::pos2(content_clip.left(), content_clip.bottom() - h),
                    Vec2::new(content_clip.width(), h),
                )
            };
            painter.rect_filled(edge_rect, CornerRadius::same(1), glow);
        }
    }
}

