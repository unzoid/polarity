//! Bitmap artwork shared by sliders and progress views.

use crate::control::Environment;
use std::rc::Rc;
use uiui_render::geometry::{Size, size};
use uiui_render::layer::{Contents, ImageData};

/// An image with a logical size in points. Template images take the app tint.
#[derive(Clone, Debug)]
pub struct Artwork {
    pub data: Rc<ImageData>,
    pub size: Size,
    pub template: bool,
}

impl Artwork {
    pub fn new(data: Rc<ImageData>, scale: f64) -> Self {
        assert!(scale.is_finite() && scale > 0.0);
        let size = size(data.width as f64 / scale, data.height as f64 / scale);
        Self { data, size, template: false }
    }

    pub(crate) fn contents(&self, env: &Environment) -> Contents {
        Contents::Image { data: self.data.clone(), tint: self.template.then(|| env.tint.resolve(env.appearance)) }
    }
}
