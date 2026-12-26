//! Loads images on background threads, so the window never freezes while one is decoded.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions, Vec2, vec2};
use fast_image_resize::{ResizeError, Resizer};
use image::{DynamicImage, ImageDecoder, ImageReader};

/// The largest texture graphics cards are guaranteed to accept.
const MAX_SIDE: u32 = 8192;

/// Halved copies are made until an image is smaller than this.
const SMALLEST_COPY: u32 = 512;

pub struct Picture {
    /// In pixels, at full size.
    pub size: Vec2,
    /// The image, then smaller and smaller copies of it, each half the size of the one before.
    /// Graphics cards make a mess of shrinking an image a lot by themselves, so the copy nearest to
    /// the size on screen is drawn instead, whatever the size of the monitor or window.
    copies: Vec<Copy>,
}

/// Only sent to the graphics card once it's drawn.
enum Copy {
    Pixels(ColorImage),
    Texture(TextureHandle),
}

impl Picture {
    pub fn new(copies: Vec<ColorImage>) -> Picture {
        let [width, height] = copies[0].resolution();

        Picture {
            size: vec2(width as f32, height as f32),
            copies: copies.into_iter().map(Copy::Pixels).collect(),
        }
    }

    /// The texture to draw when the image is `width` screen pixels wide.
    pub fn texture(&mut self, context: &Context, width: f32) -> &TextureHandle {
        let nearest = nearest_copy(self.size.x, self.copies.len(), width);
        let copy = &mut self.copies[nearest];

        if let Copy::Pixels(pixels) = copy {
            *copy = Copy::Texture(context.load_texture("image", std::mem::take(pixels), TextureOptions::LINEAR));
        }

        match copy {
            Copy::Texture(texture) => texture,
            Copy::Pixels(_) => unreachable!("it was just uploaded"),
        }
    }
}

/// The smallest copy that still has a pixel for every pixel on screen.
fn nearest_copy(full_width: f32, copies: usize, width: f32) -> usize {
    let halvings = (full_width / width.max(1.0)).log2().floor().max(0.0) as usize;

    halvings.min(copies - 1)
}

/// Reads one image, on a background thread.
type Load = dyn Fn(&Path) -> Result<Picture, Box<dyn Error>> + Send + Sync;

type Loaded = (PathBuf, Result<Picture, String>);

#[derive(Default)]
struct Queue {
    /// Most urgent first.
    waiting: Vec<PathBuf>,
    loading: HashSet<PathBuf>,
}

pub struct Images {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    loaded: Receiver<Loaded>,
    pictures: HashMap<PathBuf, Result<Picture, String>>,
    wanted: Vec<PathBuf>,
    /// How many pictures to keep on top of the wanted ones.
    spare: usize,
    /// Paths by when they were last wanted, oldest first.
    recent: Vec<PathBuf>,
}

impl Images {
    /// `load` runs on `workers` threads.
    pub fn new(
        context: &Context,
        workers: usize,
        spare: usize,
        load: impl Fn(&Path) -> Result<Picture, Box<dyn Error>> + Send + Sync + 'static,
    ) -> Images {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let load = Arc::new(load);
        let (sender, loaded) = channel();

        for _ in 0..workers {
            let (queue, load, sender, context) = (queue.clone(), load.clone(), sender.clone(), context.clone());
            std::thread::spawn(move || work(&queue, &*load, &sender, &context));
        }

        Images {
            queue,
            loaded,
            pictures: HashMap::new(),
            wanted: Vec::new(),
            spare,
            recent: Vec::new(),
        }
    }

    /// Says which images are needed, most urgent first. Replaces the previous list, so images
    /// that turned out not to be needed are never decoded.
    pub fn want(&mut self, paths: &[PathBuf]) {
        if self.wanted == paths {
            return;
        }

        self.receive();
        self.wanted = paths.to_vec();

        let wanted: HashSet<&PathBuf> = paths.iter().collect();
        self.recent.retain(|path| !wanted.contains(path));
        self.recent.extend(paths.iter().rev().cloned());
        let excess = self.recent.len().saturating_sub(paths.len() + self.spare);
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
        while let Ok((path, picture)) = self.loaded.try_recv() {
            self.queue.0.lock().unwrap().loading.remove(&path);

            // It may have been dropped from the wanted list while it was being decoded...
            if self.recent.contains(&path) {
                self.pictures.insert(path, picture);
            }
        }
    }
}

fn work(queue: &(Mutex<Queue>, Condvar), load: &Load, sender: &Sender<Loaded>, context: &Context) {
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

        let picture = load(&path).map_err(|error| error.to_string());

        if sender.send((path, picture)).is_err() {
            return;
        }

        context.request_repaint();
    }
}

/// Reads an image the right way up, without alpha if it has none.
pub fn open(path: &Path) -> Result<DynamicImage, Box<dyn Error>> {
    let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);

    Ok(if image.color().has_alpha() {
        DynamicImage::from(image.into_rgba8())
    } else {
        DynamicImage::from(image.into_rgb8())
    })
}

pub fn load(path: &Path) -> Result<Picture, Box<dyn Error>> {
    let mut image = open(path)?;

    if let Some(smaller) = shrink(&image, (MAX_SIDE, MAX_SIDE))? {
        image = smaller;
    }

    let mut copies = Vec::new();

    while image.width().max(image.height()) > SMALLEST_COPY {
        let half = (image.width().div_ceil(2), image.height().div_ceil(2));
        let Some(smaller) = shrink(&image, half)? else { break };
        copies.push(pixels(std::mem::replace(&mut image, smaller)));
    }
    copies.push(pixels(image));

    Ok(Picture::new(copies))
}

/// A copy that fits in `(width, height)`, or `None` if the image already does.
pub fn shrink(image: &DynamicImage, (width, height): (u32, u32)) -> Result<Option<DynamicImage>, ResizeError> {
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

pub fn pixels(image: DynamicImage) -> ColorImage {
    let size = [image.width() as usize, image.height() as usize];

    match image {
        DynamicImage::ImageRgb8(image) => ColorImage::from_rgb(size, image.as_raw()),
        image => ColorImage::from_rgba_unmultiplied(size, image.into_rgba8().as_raw()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_drawn_is_never_smaller_than_the_image_on_screen() {
        assert_eq!(nearest_copy(4000.0, 4, 8000.0), 0);
        assert_eq!(nearest_copy(4000.0, 4, 4000.0), 0);
        assert_eq!(nearest_copy(4000.0, 4, 2001.0), 0);
        assert_eq!(nearest_copy(4000.0, 4, 2000.0), 1);
        assert_eq!(nearest_copy(4000.0, 4, 600.0), 2);
        assert_eq!(nearest_copy(4000.0, 4, 10.0), 3);
    }

    #[test]
    fn copies_are_halved_down_to_a_small_one() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("wide.png");
        image::RgbImage::new(3001, 1000).save(&path).unwrap();

        let picture = load(&path).unwrap();

        let widths: Vec<usize> = picture
            .copies
            .iter()
            .map(|copy| match copy {
                Copy::Pixels(pixels) => pixels.resolution()[0],
                Copy::Texture(_) => panic!("nothing was drawn yet"),
            })
            .collect();
        assert_eq!(widths, [3001, 1501, 751, 376]);
    }
}
