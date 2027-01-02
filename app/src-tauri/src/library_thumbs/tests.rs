use gstreamer as gst;
use gstreamer::prelude::*;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageEncoder, Rgb, RgbImage};
use pinakin_core::config::Library;

use super::*;

struct Fixture {
    photos: PathBuf,
    cache: PathBuf,
    shared: PathBuf,
    config: Config,
    tmp: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let photos = root.join("photos");
        fs::create_dir(&photos).unwrap();
        let config = Config { library: Library { folders: vec![photos.clone()] }, ..Config::default() };
        Fixture { cache: root.join("cache"), shared: root.join("thumbnails"), photos, config, tmp }
    }

    fn thumbs(&self, limits: Limits) -> Arc<LibraryThumbs> {
        Arc::new(LibraryThumbs::new(self.cache.clone(), Some(self.shared.clone()), limits))
    }

    fn photo(&self, name: &str, width: u32, height: u32) -> PathBuf {
        let path = self.photos.join(name);
        RgbImage::from_pixel(width, height, Rgb([40, 80, 160])).save(&path).unwrap();
        path
    }

    async fn get(&self, thumbs: &Arc<LibraryThumbs>, path: &Path) -> Result<PathBuf> {
        thumbs.clone().request(path.to_owned(), self.config.clone()).await
    }

    fn cached(&self) -> Vec<PathBuf> {
        let Ok(items) = fs::read_dir(&self.cache) else { return Vec::new() };
        items.map(|i| i.unwrap().path()).collect()
    }
}

fn size_of(thumbnail: &Path) -> (u32, u32) {
    let img = image::open(thumbnail).unwrap();
    (img.width(), img.height())
}

#[tokio::test]
async fn a_photo_gets_a_small_thumbnail_that_is_then_reused() {
    let f = Fixture::new();
    let thumbs = f.thumbs(Limits::default());
    let wide = f.photo("wide.jpg", 1920, 1080);
    let thumb = f.get(&thumbs, &wide).await.unwrap();
    assert_eq!(size_of(&thumb), (480, 270));
    assert_eq!(size_of(&f.get(&thumbs, &f.photo("small.png", 30, 20)).await.unwrap()), (30, 20));

    let made = fs::metadata(&thumb).unwrap().modified().unwrap();
    assert_eq!(f.get(&thumbs, &wide).await.unwrap(), thumb);
    assert_eq!(fs::metadata(&thumb).unwrap().modified().unwrap(), made, "not made again");
}

#[tokio::test]
async fn a_changed_photo_gets_a_new_thumbnail() {
    let f = Fixture::new();
    let thumbs = f.thumbs(Limits::default());
    let photo = f.photo("a.png", 600, 300);
    let old = f.get(&thumbs, &photo).await.unwrap();
    f.photo("a.png", 300, 600);
    File::options()
        .write(true)
        .open(&photo)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1000))
        .unwrap();
    let new = f.get(&thumbs, &photo).await.unwrap();
    assert_ne!(new, old);
    assert_eq!(size_of(&new), (240, 480));
}

#[tokio::test]
async fn a_sideways_phone_photo_is_turned_upright() {
    let f = Fixture::new();
    let path = f.photos.join("phone.jpg");
    // EXIF with one entry: Orientation = 6, "turn 90 degrees clockwise".
    let exif = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
    let mut out = File::create(&path).unwrap();
    let mut encoder = JpegEncoder::new(&mut out);
    encoder.set_exif_metadata(exif).unwrap();
    encoder.encode_image(&RgbImage::new(800, 400)).unwrap();
    let thumb = f.get(&f.thumbs(Limits::default()), &path).await.unwrap();
    assert_eq!(size_of(&thumb), (240, 480));
}

#[tokio::test]
async fn a_video_gets_a_frame() {
    gst::init().unwrap();
    let f = Fixture::new();
    let path = f.photos.join("clip.mp4");
    let pipeline = gst::parse::launch(&format!(
        "videotestsrc num-buffers=30 ! video/x-raw,width=640,height=360,framerate=30/1 \
         ! videoconvert ! avenc_mpeg4 ! mp4mux ! filesink location={}",
        path.display()
    ))
    .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let done = pipeline
        .bus()
        .unwrap()
        .timed_pop_filtered(
            gst::ClockTime::from_seconds(10),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        )
        .unwrap();
    assert_eq!(done.type_(), gst::MessageType::Eos);
    pipeline.set_state(gst::State::Null).unwrap();

    let thumb = f.get(&f.thumbs(Limits::default()), &path).await.unwrap();
    assert_eq!(size_of(&thumb), (480, 270));
}

#[tokio::test]
async fn a_damaged_file_fails_alone() {
    let f = Fixture::new();
    let thumbs = f.thumbs(Limits::default());
    let garbage = f.photos.join("garbage.jpg");
    fs::write(&garbage, b"not a picture").unwrap();
    let cut = f.photo("cut.png", 400, 400);
    let bytes = fs::read(&cut).unwrap();
    fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let video = f.photos.join("broken.mp4");
    fs::write(&video, b"not a video").unwrap();
    let good = f.photo("good.png", 100, 100);

    let (a, b, c, d) = tokio::join!(
        f.get(&thumbs, &garbage),
        f.get(&thumbs, &cut),
        f.get(&thumbs, &video),
        f.get(&thumbs, &good),
    );
    for result in [a, b, c] {
        assert_eq!(result.unwrap_err().code, "thumbnail_failed");
    }
    assert!(d.is_ok());
    assert_eq!(f.cached().len(), 1, "nothing half-made is left");
    // The same file works once it is repaired.
    f.photo("garbage.jpg", 10, 10);
    assert!(f.get(&thumbs, &garbage).await.is_ok());
}

#[tokio::test]
async fn a_huge_image_is_refused_before_decoding() {
    let f = Fixture::new();
    // 400 megapixels in a small file: one bit per pixel, all black.
    let path = f.photos.join("huge.png");
    let mut encoder = png::Encoder::new(File::create(&path).unwrap(), 20_000, 20_000);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::One);
    encoder.write_header().unwrap().write_image_data(&vec![0; 2_500 * 20_000]).unwrap();

    let error = f.get(&f.thumbs(Limits::default()), &path).await.unwrap_err();
    assert_eq!(error.code, "image_too_large");
    assert!(error.message.contains("20000×20000"), "{}", error.message);
}

#[tokio::test]
async fn the_limits_are_exact_and_cover_decoded_bytes() {
    let f = Fixture::new();
    let photo = f.photo("a.png", 100, 100);
    let pixels = |max_pixels| Limits { max_pixels, ..Limits::default() };
    let bytes = |max_decoded_bytes| Limits { max_decoded_bytes, ..Limits::default() };
    for limits in [pixels(9_999), bytes(29_999)] {
        assert_eq!(f.get(&f.thumbs(limits), &photo).await.unwrap_err().code, "image_too_large");
    }
    assert!(f.get(&f.thumbs(Limits { max_decoded_bytes: 30_000, ..pixels(10_000) }), &photo).await.is_ok());
}

#[tokio::test]
async fn the_oldest_thumbnails_go_when_the_cache_is_full() {
    let f = Fixture::new();
    let photos: Vec<_> = (0..4).map(|i| f.photo(&format!("{i}.png"), 200, 200)).collect();
    let first = f.get(&f.thumbs(Limits::default()), &photos[0]).await.unwrap();
    let one = fs::metadata(&first).unwrap().len();
    // Room for three. A new value counts what is already there.
    let thumbs = f.thumbs(Limits { max_cache_bytes: one * 7 / 2, ..Limits::default() });

    let mut made = vec![first];
    for (age, photo) in photos.iter().enumerate().skip(1) {
        // Make the order certain, whatever the clock's resolution.
        for (i, thumb) in made.iter().enumerate() {
            let time = UNIX_EPOCH + Duration::from_secs((i + 1) as u64);
            if let Ok(file) = File::options().write(true).open(thumb) {
                file.set_modified(time).unwrap();
            }
        }
        made.push(f.get(&thumbs, photo).await.unwrap());
        assert_eq!(made.len(), age + 1);
    }
    let left: Vec<bool> = made.iter().map(|t| t.exists()).collect();
    assert_eq!(left, [false, true, true, true]);
}

#[tokio::test]
async fn files_outside_the_library_get_nothing_even_when_cached() {
    let mut f = Fixture::new();
    let thumbs = f.thumbs(Limits::default());
    let outside = f.tmp.path().join("secret.png");
    RgbImage::new(10, 10).save(&outside).unwrap();
    assert_eq!(f.get(&thumbs, &outside).await.unwrap_err().code, "path_not_allowed");
    assert_eq!(f.get(&thumbs, &f.photos.join("gone.png")).await.unwrap_err().code, "io");
    assert!(f.cached().is_empty());

    let photo = f.photo("a.png", 10, 10);
    f.get(&thumbs, &photo).await.unwrap();
    f.config.library.folders.clear();
    assert_eq!(f.get(&thumbs, &photo).await.unwrap_err().code, "path_not_allowed");
}

/// Writes a red 512 pixel file manager thumbnail of `photo`.
fn file_manager_thumbnail(f: &Fixture, size: &str, photo: &Path, modified: u64) {
    let uri = glib::filename_to_uri(photo, None).unwrap();
    let hash = glib::compute_checksum_for_data(glib::ChecksumType::Md5, uri.as_bytes()).unwrap();
    let dir = f.shared.join(size);
    fs::create_dir_all(&dir).unwrap();
    let mut encoder = png::Encoder::new(File::create(dir.join(format!("{hash}.png"))).unwrap(), 512, 512);
    encoder.set_color(png::ColorType::Rgb);
    encoder.add_text_chunk("Thumb::URI".into(), uri.to_string()).unwrap();
    encoder.add_text_chunk("Thumb::MTime".into(), modified.to_string()).unwrap();
    let red: Vec<u8> = [255, 0, 0].repeat(512 * 512);
    encoder.write_header().unwrap().write_image_data(&red).unwrap();
}

#[tokio::test]
async fn a_file_managers_thumbnail_is_used_only_while_it_is_right() {
    let f = Fixture::new();
    let is_red = |p: &Path| image::open(p).unwrap().to_rgb8().get_pixel(5, 5)[0] > 200;
    for (name, size, age, used) in [
        ("fresh.png", "x-large", 0, true),
        ("larger.png", "xx-large", 0, true),
        ("stale.png", "x-large", 60, false),
        ("too-small.png", "large", 0, false),
    ] {
        let photo = f.photo(name, 600, 600);
        let modified =
            fs::metadata(&photo).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs();
        file_manager_thumbnail(&f, size, &photo, modified - age);
        let thumb = f.get(&f.thumbs(Limits::default()), &photo).await.unwrap();
        assert_eq!(is_red(&thumb), used, "{name}");
        assert_eq!(size_of(&thumb), (480, 480));
    }
}

#[tokio::test]
async fn making_waits_for_a_turn_but_the_cache_does_not() {
    let f = Fixture::new();
    let thumbs = f.thumbs(Limits::default());
    let ready = f.photo("ready.png", 50, 50);
    let waiting = f.photo("waiting.png", 50, 50);
    f.get(&thumbs, &ready).await.unwrap();

    let turns = thumbs.jobs.acquire_many(JOBS as u32).await.unwrap();
    assert!(f.get(&thumbs, &ready).await.is_ok());
    let request = f.get(&thumbs, &waiting);
    tokio::pin!(request);
    assert!(tokio::time::timeout(Duration::from_millis(200), &mut request).await.is_err());
    assert_eq!(f.cached().len(), 1);
    drop(turns);
    assert!(request.await.is_ok());

    let both = tokio::join!(f.get(&thumbs, &waiting), f.get(&thumbs, &waiting));
    assert_eq!(both.0.unwrap(), both.1.unwrap());
}

#[tokio::test]
async fn large_photos_are_decoded_one_at_a_time() {
    let f = Fixture::new();
    let thumbs = f.thumbs(Limits { large_pixels: 10_000, ..Limits::default() });
    let large = f.photo("large.png", 101, 100);
    let small = f.photo("small.png", 100, 100);

    let other = thumbs.large.lock().await;
    assert!(f.get(&thumbs, &small).await.is_ok());
    let request = f.get(&thumbs, &large);
    tokio::pin!(request);
    assert!(tokio::time::timeout(Duration::from_millis(200), &mut request).await.is_err());
    drop(other);
    assert!(request.await.is_ok());
}
