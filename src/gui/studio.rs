use super::*;
use crate::layout::{CAPACITY, Layout, SIDE};
use egui::{Align2, FontId, Rect, Sense, Stroke, StrokeKind, Vec2, vec2};

fn monitor(p: &egui::Painter, r: Rect, id: i32, selected: bool, online: bool) {
    let rim = if selected {
        ACCENT
    } else {
        Color32::from_rgb(106, 124, 146)
    };
    p.rect(
        r,
        5,
        Color32::from_rgb(12, 18, 26),
        Stroke::new(if selected { 1.7_f32 } else { 1.0_f32 }, rim),
        StrokeKind::Inside,
    );
    let glass = r.shrink(4.);
    let (base, fold, glint) = match (id - 1) % 4 {
        0 => ([18, 52, 74], [23, 93, 131], [42, 146, 178]),
        1 => ([35, 46, 79], [54, 73, 122], [86, 111, 164]),
        2 => ([29, 55, 61], [35, 83, 91], [65, 117, 124]),
        _ => ([56, 46, 76], [82, 63, 111], [122, 89, 144]),
    };
    let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    p.rect_filled(glass, 2, rgb(base));
    let point = |x: f32, y: f32| glass.min + glass.size() * vec2(x, y);
    p.add(egui::Shape::convex_polygon(
        vec![
            point(0.46, 1.),
            point(0.79, 0.31),
            point(0.99, 0.12),
            point(0.99, 0.96),
            point(0.965, 1.),
        ],
        rgb(fold),
        Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        vec![point(0.46, 1.), point(0.79, 0.31), point(0.69, 0.78)],
        rgb(glint),
        Stroke::NONE,
    ));
    p.text(
        glass.left_top() + vec2(6., 1.),
        Align2::LEFT_TOP,
        format!("{id:02}"),
        FontId::proportional((glass.height() - 17.).clamp(15., 22.)),
        Color32::WHITE,
    );
    let status = if id == 1 {
        "Pengelola"
    } else if online {
        "Terhubung"
    } else {
        "Tersedia"
    };
    p.text(
        glass.left_bottom() + vec2(6., -1.),
        Align2::LEFT_BOTTOM,
        status,
        FontId::proportional(10.),
        INK,
    );
    let foot = r.center_bottom();
    p.line_segment([foot, foot + vec2(0., 3.)], Stroke::new(2.0_f32, rim));
    p.line_segment(
        [foot + vec2(-8., 4.), foot + vec2(8., 4.)],
        Stroke::new(2.0_f32, rim),
    );
    if online {
        p.circle_filled(glass.right_top() + vec2(-6., 6.), 3., ONLINE);
    }
}

impl App {
    pub(super) fn arrangement(&mut self, ui: &mut egui::Ui) {
        let full = !self.layout.lock().unwrap().cells.contains(&0);
        ui.horizontal(|ui| {
            title(ui, "Susunan layar");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!full, egui::Button::new("+  Tambah layar"))
                    .clicked()
                {
                    let mut layout = self.layout.lock().unwrap();
                    if let Some(id) = layout.add() {
                        self.selected = id;
                    }
                    self.layout_warning = save_layout(&layout);
                }
                if self.selected != 1
                    && ui
                        .add_enabled(
                            self.control.is_none(),
                            egui::Button::new(format!("Hapus layar {:02}", self.selected)),
                        )
                        .clicked()
                {
                    let mut layout = self.layout.lock().unwrap();
                    if let Some(idx) = layout.cells.iter().position(|id| *id == self.selected) {
                        layout.cells[idx] = 0;
                    }
                    self.selected = 1;
                    self.layout_warning = save_layout(&layout);
                }
            });
        });
        let grid = self.layout.lock().unwrap().clone();
        let count = grid.cells.iter().filter(|&&id| id != 0).count();
        ui.horizontal(|ui| {
            ui.colored_label(MUTED, "Seret layar mengikuti posisinya di meja.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{count} / {CAPACITY} layar"))
                        .monospace()
                        .small()
                        .color(MUTED),
                );
            });
        });
        ui.add_space(2.);
        let rows = usize::min(
            SIDE,
            (grid.cells.iter().rposition(|v| *v != 0).unwrap_or(0) / SIDE) + 2,
        );
        let board_space = ui.ctx().available_rect().height() - 184.;
        let row_height = (board_space / rows as f32).clamp(45., 67.);
        let height = rows as f32 * row_height + 16.;
        let (bounds, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let p = ui.painter_at(bounds);
        p.rect(
            bounds,
            8,
            Color32::from_rgb(14, 19, 25),
            Stroke::new(1.0_f32, LINE),
            StrokeKind::Inside,
        );
        let area = bounds.shrink(8.);
        for y in 0..(area.height() / 12.) as u32 {
            for x in 0..(area.width() / 12.) as u32 {
                p.circle_filled(
                    area.min + vec2(6. + x as f32 * 12., 6. + y as f32 * 12.),
                    0.75,
                    Color32::from_rgb(49, 61, 73),
                );
            }
        }
        let cell = vec2(area.width() / SIDE as f32, area.height() / rows as f32);
        let monitor_size = vec2((cell.x - 12.).min(107.), (row_height - 9.).min(48.));
        let point = ui.ctx().pointer_interact_pos();
        let drop_index = point.filter(|pt| area.contains(*pt)).map(|pt| {
            let pos = pt - area.min;
            ((pos.y / cell.y) as usize).min(rows - 1) * SIDE
                + ((pos.x / cell.x) as usize).min(SIDE - 1)
        });
        let mut commit = None;
        for (index, &id) in grid.cells.iter().enumerate().take(rows * SIDE) {
            let center =
                area.min + vec2((index % SIDE) as f32 + 0.5, (index / SIDE) as f32 + 0.5) * cell;
            let r = Rect::from_center_size(center - vec2(0., 2.), monitor_size);
            if self.drag.is_some() && drop_index == Some(index) {
                p.rect_stroke(
                    r.expand(4.),
                    7,
                    Stroke::new(1.5_f32, ACCENT),
                    StrokeKind::Inside,
                );
            }
            if id == 0 {
                for direction in [Vec2::X, Vec2::Y] {
                    p.line_segment(
                        [center - direction * 3., center + direction * 3.],
                        Stroke::new(1.0_f32, LINE),
                    );
                }
                continue;
            }
            let hit = ui
                .interact(r, ui.id().with(("screen", id)), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::Grab);

            hit.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Pindahkan layar {id:02}"),
                )
            });
            if hit.gained_focus() || hit.clicked() || hit.drag_started() {
                self.selected = id;
            }
            if hit.clicked() || hit.drag_started() {
                hit.request_focus();
            }
            if hit.drag_started() {
                self.drag = Some(id);
            }
            if self.drag != Some(id) {
                monitor(&p, r, id, self.selected == id, self.online.contains(&id));
            }
            if hit.drag_stopped() {
                commit = drop_index.map(|idx| (id, idx));
                self.drag = None;
            }
            if hit.has_focus() {
                let offset = ui.input(|i| {
                    [
                        (egui::Key::ArrowLeft, -1, 0),
                        (egui::Key::ArrowRight, 1, 0),
                        (egui::Key::ArrowUp, 0, -1),
                        (egui::Key::ArrowDown, 0, 1),
                    ]
                    .into_iter()
                    .find(|(key, ..)| i.key_pressed(*key))
                });
                if let Some((_, dx, dy)) = offset {
                    let (x, y) = ((index % SIDE) as i32 + dx, (index / SIDE) as i32 + dy);
                    if (0..SIDE as i32).contains(&x) && (0..SIDE as i32).contains(&y) {
                        commit = Some((id, y as usize * SIDE + x as usize));
                    }
                }
            }
        }
        if let (Some(id), Some(pos)) = (self.drag, point) {
            monitor(
                &p,
                Rect::from_center_size(pos, monitor_size),
                id,
                true,
                self.online.contains(&id),
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if let Some((id, idx)) = commit {
            let mut grid = self.layout.lock().unwrap();
            grid.place(id, idx);
            self.layout_warning = save_layout(&grid);
        }

        if let Some(problem) = &self.layout_warning {
            ui.colored_label(ERROR, problem);
        }
    }
}
fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("muzzy/layout-v1.txt"))
}
pub(super) fn load_layout() -> Layout {
    let Some(text) = path().and_then(|path| std::fs::read_to_string(path).ok()) else {
        return Layout::default();
    };
    let cells: Option<Vec<i32>> = text
        .split_whitespace()
        .map(|word| word.parse().ok())
        .collect();
    let Some(cells) = cells.and_then(|v| <[i32; CAPACITY]>::try_from(v).ok()) else {
        return Layout::default();
    };
    let mut seen = std::collections::HashSet::new();
    if !cells.contains(&1)
        || cells
            .iter()
            .any(|&id| id != 0 && (!(1..=CAPACITY as i32).contains(&id) || !seen.insert(id)))
    {
        return Layout::default();
    }
    Layout { cells }
}
fn save_layout(layout: &Layout) -> Option<String> {
    let result = (|| -> std::io::Result<()> {
        let path = path().ok_or(std::io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(
            &temp,
            layout
                .cells
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        )?;
        std::fs::rename(temp, path)
    })();
    result
        .err()
        .map(|e| format!("Susunan belum tersimpan: {e}"))
}
