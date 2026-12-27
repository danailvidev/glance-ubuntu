use super::*;
use opencv::{
    core::{Ptr, Size},
    imgproc,
    objdetect::{FaceDetectorYN, FaceRecognizerSF},
    prelude::*,
};
fn dot(a: &Face, b: &Face) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn unit(mut a: Face) -> Result<Face> {
    let norm = dot(&a, &a).sqrt();
    ensure!(norm.is_finite() && norm > 0.);
    for x in &mut a {
        *x /= norm;
    }
    Ok(a)
}
pub struct Engine {
    det: Ptr<FaceDetectorYN>,
    rec: Ptr<FaceRecognizerSF>,
}
impl Engine {
    pub fn new() -> Result<Self> {
        opencv::core::set_num_threads(2)?;
        Ok(Self {
            det: FaceDetectorYN::create(
                "models/face_detection_yunet_2023mar.onnx",
                "",
                Size::new(640, 480),
                0.85,
                0.3,
                5000,
                0,
                0,
            )?,
            rec: FaceRecognizerSF::create_def("models/face_recognition_sface_2021dec.onnx", "")?,
        })
    }
    fn read(&mut self, jpg: &[u8]) -> Result<Option<(Face, f32)>> {
        let mut decoder = jpeg_decoder::Decoder::new(jpg);
        decoder.set_max_decoding_buffer_size(16_000_000);
        let rgb = decoder.decode()?;
        let info = decoder.info().context("missing JPEG metadata")?;
        ensure!(info.pixel_format == jpeg_decoder::PixelFormat::RGB24);
        let row = Mat::from_slice(&rgb)?;
        let src = row.reshape(3, info.height.into())?;
        let mut image = Mat::default();
        imgproc::cvt_color_def(&src, &mut image, imgproc::COLOR_RGB2BGR)?;
        if image.cols() > 640 {
            let mut small = Mat::default();
            let scale = 640. / image.cols() as f64;
            imgproc::resize(
                &image,
                &mut small,
                Size::default(),
                scale,
                scale,
                imgproc::INTER_LINEAR,
            )?;
            image = small;
        }
        self.det.set_input_size(image.size()?)?;
        let mut faces = Mat::default();
        self.det.detect(&image, &mut faces)?;
        if faces.rows() != 1 {
            return Ok(None);
        }
        let p = faces.data_typed::<f32>()?;
        let dx = p[6] - p[4];
        let dy = p[7] - p[5];
        let span = dx * dx + dy * dy;
        if p[2] < 80. || span < 625. {
            return Ok(None);
        }
        let yaw = ((p[8] - p[4]) * dx + (p[9] - p[5]) * dy) / span - 0.5;
        let mut aligned = Mat::default();
        let mut feature = Mat::default();
        self.rec.align_crop(&image, &faces, &mut aligned)?;
        self.rec.feature(&aligned, &mut feature)?;
        Ok(Some((unit(feature.data_typed::<f32>()?.try_into()?)?, yaw)))
    }
}

#[derive(Default)]
struct Batch(Vec<Face>);
type Sample = Option<(Face, f32)>;
impl Batch {
    fn add(&mut self, s: Sample) -> Option<Face> {
        if let Some((a, y)) = s {
            if y.abs() <= 0.12 && self.0.iter().all(|v| dot(v, &a) >= 0.65) {
                self.0.push(a);
                if self.0.len() == 6 {
                    return unit(std::array::from_fn(|i| self.0.iter().map(|x| x[i]).sum())).ok();
                }
                return None;
            }
        }
        self.0.clear();
        None
    }
}
#[derive(Default)]
struct Scan {
    front: usize,
    total: f32,
    turned: i32,
}
impl Scan {
    fn accept(&mut self, r: &Face, s: Sample) -> bool {
        let Some((_, y)) = s.filter(|(f, y)| y.is_finite() && dot(r, f) >= 0.53) else {
            *self = Self::default();
            return false;
        };
        if self.front < 3 {
            if y.abs() <= 0.09 {
                self.front += 1;
                self.total += y
            } else {
                *self = Self::default()
            }
            return false;
        }
        let delta = y - self.total / 3.;
        if delta.abs() >= 0.12 && delta * self.turned as f32 >= 0. {
            self.turned += delta.signum() as i32
        } else {
            self.turned = 0
        }
        self.turned.abs() == 3
    }
}
pub const DEVICE: &str = "/dev/v4l/by-path/pci-0000:00:14.0-usb-0:3:1.0-video-index0";
fn camera(path: &str) -> Result<rscam::Camera> {
    let mut c = rscam::new(path)?;
    c.start(&rscam::Config {
        interval: (1, 30),
        resolution: (640, 480),
        format: b"MJPG",
        nbuffers: 2,
        ..Default::default()
    })?;
    Ok(c)
}
pub fn now() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    assert_eq!(
        unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) },
        0
    );
    ts.tv_sec * 1000 + ts.tv_nsec / 1000000
}
impl Engine {
    pub fn capture(&mut self, reference: Option<&Face>) -> Result<Face> {
        let mut batch = Batch::default();
        let mut scan = Scan::default();
        let end = now() + if reference.is_some() { 6000 } else { 12000 };
        // A wedged V4L2 driver must not leave the service armed with stale frames.
        struct Alarm;
        impl Drop for Alarm {
            fn drop(&mut self) {
                unsafe {
                    libc::alarm(0);
                }
            }
        }
        let _alarm = Alarm;
        unsafe {
            libc::alarm(16);
        }
        let cam = camera(DEVICE)?;
        while now() < end {
            let frame = cam.capture()?;
            let sample = self.read(&frame)?;
            if now() >= end {
                break;
            }
            if let Some(r) = reference {
                if scan.accept(r, sample) {
                    return Ok(*r);
                }
            } else if let Some(f) = batch.add(sample) {
                return Ok(f);
            }
        }
        anyhow::bail!("no match or insufficient motion")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore]
    fn samples() -> Result<()> {
        let dir = std::env::var("SAMPLES")?;
        let mut engine = Engine::new()?;
        let mut read = |id| -> Result<Face> {
            Ok(engine
                .read(&fs::read(format!("{dir}/glance-{id}.jpg"))?)?
                .context("no face")?
                .0)
        };
        let a = read('a')?;
        let b = read('b')?;
        let c = read('c')?;
        assert!(dot(&a, &b) > 0.53);
        assert!(dot(&a, &c) < 0.53);
        Ok(())
    }
    #[test]
    fn motion() {
        let mut a = [0.; 128];
        a[0] = 1.;
        let mut b = [0.; 128];
        b[1] = 1.;
        let mut scan = Scan::default();
        for _ in 0..10 {
            assert!(!scan.accept(&a, Some((a, 0.))))
        }
        assert!(!scan.accept(&a, Some((b, 0.))));
        for _ in 0..4 {
            assert!(!scan.accept(&a, Some((a, 0.16))))
        }
        for y in [0., 0., 0., 0.16, 0.16] {
            assert!(!scan.accept(&a, Some((a, y))))
        }
        assert!(scan.accept(&a, Some((a, 0.16))));
        let mut batch = Batch::default();
        for i in 0..10 {
            assert!(batch
                .add(Some((if i % 2 == 0 { a } else { b }, 0.)))
                .is_none());
        }
        for _ in 0..5 {
            assert!(batch.add(Some((a, 0.))).is_none());
        }
        assert_eq!(batch.add(Some((a, 0.))), Some(a));
    }
    #[test]
    fn absent_device() {
        assert!(camera("/dev/no-such-camera").is_err());
    }
}
