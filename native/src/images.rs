//! Loads images on background threads, so the window never freezes while one is decoded.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions, Vec2, vec2};
use fast_image_resize::{ResizeError, Resizer};
use image::{DynamicImage, ImageDecoder, ImageReader};

const WORKERS: usize = 4;

/// Images kept decoded, on top of the ones needed right now.
const SPARE_IMAGES: usize = 6;

/// The largest texture graphics cards are guaranteed to accept.
const MAX_SIDE: u32 = 8192;

/// Images are shrunk to this for normal viewing: graphics cards make a mess of shrinking a large
/// image by themselves. The full image is only sent to the card when it's zoomed into.
const FITTED_SIZE: (u32, u32) = (3840, 2160);

struct Decoded {
    fitted: ColorImage,
    /// `None` when `fitted` already is the full image.
    full: Option<ColorImage>,
}

pub struct Picture {
    /// In pixels, at full size.
    pub size: Vec2,
    fitted: TextureHandle,
    full: Option<Full>,
}

enum Full {
    Pixels(ColorImage),
    Texture(TextureHandle),
}

impl Picture {
    /// The texture to draw when each image pixel covers `scale` screen pixels.
    pub fn texture(&mut self, context: &Context, scale: f32) -> &TextureHandle {
        let is_fitted_enough = self.size.x * scale <= self.fitted.resolution_vec2().x * 1.05;

        if is_fitted_enough || self.full.is_none() {
            return &self.fitted;
        }

        if let Some(Full::Pixels(pixels)) = &mut self.full {
            let texture = context.load_texture("full", std::mem::take(pixels), TextureOptions::LINEAR);
            self.full = Some(Full::Texture(texture));
        }

        match &self.full {
            Some(Full::Texture(texture)) => texture,
            _ => &self.fitted,
        }
    }
}

type Loaded = (PathBuf, Result<Decoded, String>);

#[derive(Default)]
struct Queue {
    /// Most urgent first.
    waiting: Vec<PathBuf>,
    loading: HashSet<PathBuf>,
}

pub struct Images {
    context: Context,
    queue: Arc<(Mutex<Queue>, Condvar)>,
    loaded: Receiver<Loaded>,
    pictures: HashMap<PathBuf, Result<Picture, String>>,
    /// Paths by when they were last wanted, oldest first.
    recent: Vec<PathBuf>,
}

impl Images {
    pub fn new(context: &Context) -> Images {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let (sender, loaded) = channel();

        for _ in 0..WORKERS {
            let (queue, sender, context) = (queue.clone(), sender.clone(), context.clone());
            std::thread::spawn(move || work(&queue, &sender, &context));
        }

        Images {
            context: context.clone(),
            queue,
            loaded,
            pictures: HashMap::new(),
            recent: Vec::new(),
        }
    }

    /// Says which images are needed, most urgent first. Replaces the previous list, so images
    /// that turned out not to be needed are never decoded.
    pub fn want(&mut self, paths: &[PathBuf]) {
        self.receive();

        self.recent.retain(|path| !paths.contains(path));
        self.recent.extend(paths.iter().rev().cloned());
        let excess = self.recent.len().saturating_sub(paths.len() + SPARE_IMAGES);
        for path in self.recent.drain(..excess) {
            self.pictures.remove(&path);
        }

        let (queue, wake) = &*self.queue;
        let mut queue = queue.lock().unwrap();
        queue.waiting = paths
            .iter()
            .filter(|path| !self.pictures.contains_key(*path) && !queue.loading.contains(*path))
            .cloned()
            .collect();
        wake.notify_all();
    }

    /// The picture if it's ready, `None` while it's loading, or why it can't be shown.
    pub fn get(&mut self, path: &Path) -> Option<Result<&mut Picture, &str>> {
        self.receive();

        self.pictures
            .get_mut(path)
            .map(|picture| picture.as_mut().map_err(|error| error.as_str()))
    }

    fn receive(&mut self) {
        while let Ok((path, decoded)) = self.loaded.try_recv() {
            self.queue.0.lock().unwrap().loading.remove(&path);

            // It may have been dropped from the wanted list while it was being decoded...
            if self.recent.contains(&path) {
                let picture = decoded.map(|decoded| self.upload(decoded));
                self.pictures.insert(path, picture);
            }
        }
    }

    fn upload(&self, decoded: Decoded) -> Picture {
        let [width, height] = decoded.full.as_ref().unwrap_or(&decoded.fitted).resolution();

        Picture {
            size: vec2(width as f32, height as f32),
            fitted: self
                .context
                .load_texture("fitted", decoded.fitted, TextureOptions::LINEAR),
            full: decoded.full.map(Full::Pixels),
        }
    }
}

fn work(queue: &(Mutex<Queue>, Condvar), sender: &Sender<Loaded>, context: &Context) {
    let (queue, wake) = queue;

    loop {
        let path = {
            let mut queue = wake
                .wait_while(queue.lock().unwrap(), |queue| queue.waiting.is_empty())
                .unwrap();
            let path = queue.waiting.remove(0);
            queue.loading.insert(path.clone());
            path
        };

        let decoded = decode(&path).map_err(|error| error.to_string());

        if sender.send((path, decoded)).is_err() {
            return;
        }

        context.request_repaint();
    }
}

fn decode(path: &Path) -> Result<Decoded, Box<dyn Error>> {
    let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);

    let mut image = if image.color().has_alpha() {
        DynamicImage::from(image.into_rgba8())
    } else {
        DynamicImage::from(image.into_rgb8())
    };

    if let Some(smaller) = shrink(&image, (MAX_SIDE, MAX_SIDE))? {
        image = smaller;
    }

    Ok(match shrink(&image, FITTED_SIZE)? {
        Some(fitted) => Decoded {
            fitted: pixels(fitted),
            full: Some(pixels(image)),
        },
        None => Decoded {
            fitted: pixels(image),
            full: None,
        },
    })
}

/// A copy that fits in `(width, height)`, or `None` if the image already does.
fn shrink(image: &DynamicImage, (width, height): (u32, u32)) -> Result<Option<DynamicImage>, ResizeError> {
    let scale = f64::min(
        f64::from(width) / f64::from(image.width()),
        f64::from(height) / f64::from(image.height()),
    );

    if scale >= 1.0 {
        return Ok(None);
    }

    let scaled = |side: u32| (f64::from(side) * scale).round().max(1.0) as u32;
    let mut smaller = DynamicImage::new(scaled(image.width()), scaled(image.height()), image.color());
    Resizer::new().resize(image, &mut smaller, None)?;

    Ok(Some(smaller))
}

fn pixels(image: DynamicImage) -> ColorImage {
    let size = [image.width() as usize, image.height() as usize];

    match image {
        DynamicImage::ImageRgb8(image) => ColorImage::from_rgb(size, image.as_raw()),
        image => ColorImage::from_rgba_unmultiplied(size, image.into_rgba8().as_raw()),
    }
}
