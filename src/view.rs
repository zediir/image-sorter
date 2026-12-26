//! Zooming and panning, shared by both images so they always show the same spot.

use eframe::egui::{Color32, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};

use crate::images::Picture;

const MAX_ZOOM: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// 1 fits the whole image in its area.
    zoom: f32,
    /// The spot at the middle of the area: (0, 0) is the image's top left, (1, 1) its bottom right.
    center: Vec2,
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: 1.0,
            center: vec2(0.5, 0.5),
        }
    }
}

impl View {
    /// Where the image goes on screen. It may reach outside `area`, and is then cut off.
    fn place(&self, area: Rect, image: Vec2) -> Rect {
        let size = image * (area.size() / image).min_elem() * self.zoom;

        Rect::from_min_size(area.center() - self.center * size, size)
    }

    /// Zooms while keeping whatever is under the pointer in place.
    fn zoom_at(&mut self, factor: f32, pointer: Pos2, area: Rect, image: Vec2) {
        let before = self.place(area, image);
        let spot = (pointer - before.min) / before.size();

        self.zoom = (self.zoom * factor).clamp(1.0, MAX_ZOOM);

        let size = self.place(area, image).size();
        self.center = spot - (pointer - area.center()) / size;
        self.keep_in(area, image);
    }

    fn pan(&mut self, movement: Vec2, area: Rect, image: Vec2) {
        self.center -= movement / self.place(area, image).size();
        self.keep_in(area, image);
    }

    /// Stops the image from being dragged away from the edges of its area.
    fn keep_in(&mut self, area: Rect, image: Vec2) {
        let half_visible = area.size() / self.place(area, image).size() / 2.0;
        let limit = |center: f32, half: f32| {
            if half >= 0.5 {
                0.5
            } else {
                center.clamp(half, 1.0 - half)
            }
        };

        self.center = vec2(
            limit(self.center.x, half_visible.x),
            limit(self.center.y, half_visible.y),
        );
    }

    /// Draws the picture in `area` and handles the mouse: wheel to zoom, drag to move,
    /// double-click to see the whole image again.
    pub fn show(&mut self, ui: &mut Ui, area: Rect, picture: &mut Picture) {
        let response = ui.allocate_rect(area, Sense::click_and_drag());

        if response.double_clicked() {
            *self = View::default();
        }

        if response.dragged() {
            self.pan(response.drag_delta(), area, picture.size);
        }

        if let Some(pointer) = response.hover_pos() {
            let factor = ui.input(|input| (input.smooth_scroll_delta().y * 0.005).exp() * input.zoom_delta());

            if factor != 1.0 {
                self.zoom_at(factor, pointer, area, picture.size);
            }
        }

        self.draw(ui, area, picture);
    }

    pub fn draw(&self, ui: &Ui, area: Rect, picture: &mut Picture) {
        // The other image may have another shape, or its area another size, so what the shared view
        // points at can be beyond the edge here.
        let mut shown = *self;
        shown.keep_in(area, picture.size);

        let rect = shown.place(area, picture.size);
        let width = rect.width() * ui.ctx().pixels_per_point();
        let texture = picture.texture(ui.ctx(), width).id();
        let whole_texture = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

        ui.painter_at(area).image(texture, rect, whole_texture, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        min: pos2(100.0, 50.0),
        max: pos2(900.0, 650.0),
    };
    const IMAGE: Vec2 = vec2(4000.0, 2000.0);

    #[test]
    fn the_whole_image_is_shown_centered_at_first() {
        let rect = View::default().place(AREA, IMAGE);

        assert_eq!(rect, Rect::from_center_size(AREA.center(), vec2(800.0, 400.0)));
    }

    #[test]
    fn zooming_keeps_the_spot_under_the_pointer_in_place() {
        let mut view = View::default();
        let pointer = pos2(400.0, 330.0);
        let spot = |view: &View| {
            let rect = view.place(AREA, IMAGE);
            (pointer - rect.min) / rect.size()
        };
        let before = spot(&view);

        view.zoom_at(4.0, pointer, AREA, IMAGE);

        assert!((spot(&view) - before).length() < 1e-4);
    }

    #[test]
    fn the_image_cannot_be_dragged_out_of_its_area() {
        let mut view = View::default();
        view.zoom_at(4.0, AREA.center(), AREA, IMAGE);

        view.pan(vec2(99_999.0, 99_999.0), AREA, IMAGE);

        assert!((view.place(AREA, IMAGE).min - AREA.min).length() < 0.01);
    }
}
