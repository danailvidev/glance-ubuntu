pub mod ui;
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
        self.analyze(jpg, None)
    }
    fn analyze(&mut self, jpg: &[u8], mut preview: Option<&mut ui::Preview>) -> Result<Sample> {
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
        if let Some(view) = preview.as_deref_mut() {
            view.update(
                image.data_bytes()?,
                image.cols() as usize,
                image.rows() as usize,
            );
            view.count = faces.rows();
        }
        if faces.rows() != 1 {
            return Ok(None);
        }
        let p = faces.data_typed::<f32>()?;
        if let Some(view) = preview {
            view.track(p);
        }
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
struct Batch(Vec<Face>, i64);
type Sample = Option<(Face, f32)>;
impl Batch {
    fn timed(&mut self, s: Sample, ms: i64) -> Option<Face> {
        if ms < self.1 {
            return None;
        }
        self.1 = ms + 200;
        self.add(s)
    }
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
// Slots: centered, negative camera yaw, positive camera yaw.
pub type Angles = [Face; 3];
use zeroize::Zeroizing;
struct Guide {
    poses: Zeroizing<Angles>,
    batch: PoseBatch,
    stage: usize,
    side: i8,
}
impl Default for Guide {
    fn default() -> Self {
        Self {
            poses: Zeroizing::new([[0.; 128]; 3]),
            batch: PoseBatch::default(),
            stage: 0,
            side: 0,
        }
    }
}
impl Guide {
    fn push(&mut self, anchor: &Face, s: Sample, ms: i64) {
        if self.stage >= 3 {
            return;
        }
        let side = if self.stage == 1 && self.batch.samples.is_empty() {
            if s.is_some_and(|(_, y)| y < 0.) {
                -1
            } else {
                1
            }
        } else {
            self.side
        };
        let result = self.batch.take(anchor, s, side, ms);
        if !self.batch.samples.is_empty() {
            self.side = side;
        }
        if let Some(avg) = result {
            self.poses[match side {
                -1 => 1,
                1 => 2,
                _ => 0,
            }] = avg;
            self.stage += 1;
            self.side = -side;
            self.batch = PoseBatch::default();
        }
    }
}

#[derive(Default)]
struct PoseBatch {
    samples: Vec<Face>,
    next: i64,
}
impl PoseBatch {
    fn take(&mut self, anchor: &Face, sample: Sample, side: i8, ms: i64) -> Option<Face> {
        if ms < self.next {
            return None;
        }
        let (face, yaw) = sample?;
        if !pose_ok(side, yaw) {
            return None;
        }
        // Never learn from a frame that fails the original enrollment check.
        let score = dot(anchor, &face);
        if score < 0.53 || !score.is_finite() {
            if score < 0.25 {
                self.samples.clear();
            }
            return None;
        }
        if !self.samples.iter().all(|other| dot(other, &face) >= 0.65) {
            return None;
        }
        self.samples.push(face);
        self.next = ms + 200;
        if self.samples.len() != 8 {
            return None;
        }
        unit(std::array::from_fn(|i| {
            self.samples.iter().map(|f| f[i]).sum()
        }))
        .ok()
    }
}
fn pose_ok(side: i8, y: f32) -> bool {
    if side == 0 {
        y.abs() <= 0.09
    } else {
        (0.12..=0.28).contains(&(y * side as f32))
    }
}
#[derive(Default)]
struct Scan {
    front: usize,
    total: f32,
    turned: i32,
}
impl Scan {
    fn identity(&self, r: &Face, s: &Sample, angles: Option<&Angles>) -> bool {
        let Some((f, y)) = s else { return false };
        if !y.is_finite() {
            return false;
        }
        if dot(r, f) >= 0.53 {
            return true;
        }
        let Some(poses) = angles else { return false };
        let slot = if self.front < 3 || y.abs() <= 0.09 {
            0
        } else if *y < 0. {
            1
        } else {
            2
        };
        dot(&poses[slot], f) >= 0.53
    }
    #[cfg(test)]
    fn accept(&mut self, r: &Face, s: Sample) -> bool {
        self.step(r, s, None)
    }
    fn step(&mut self, r: &Face, s: Sample, angles: Option<&Angles>) -> bool {
        let Some((_, y)) = s.filter(|_| self.identity(r, &s, angles)) else {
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
#[derive(Default)]
struct Report {
    frames: usize,
    faces: usize,
    identities: usize,
    straight: usize,
    turned: i32,
}
impl Report {
    fn observe(&mut self, scan: &Scan, seen: bool, matched: bool) {
        self.frames += 1;
        self.faces += usize::from(seen);
        self.identities += usize::from(matched);
        self.straight = self.straight.max(scan.front);
        self.turned = self.turned.max(scan.turned.abs());
    }
    fn reason(&self) -> &'static str {
        match (self.frames,self.faces,self.identities,self.straight){
 (0,_,_,_)=>"Camera did not provide a usable frame before timeout.",
 (_,0,_,_)=>"No clear single face. Check the shutter, lighting and distance.",
 (_,_,0,_)=>"No identity match. Try even front lighting and face the camera directly.",
 (_,_,_,0..=2)=>"Face forward and hold still until prompted. Three consecutive matching frames are required.",
 _=>"Turn slightly to one side and hold. The motion sequence was incomplete or interrupted."
 }
    }
}
pub const DEVICE: &str = "/dev/v4l/by-path/pci-0000:00:14.0-usb-0:3:1.0-video-index0";
fn open_for_prompt<T>(
    mut open: impl FnMut() -> Result<T>,
    shown: impl Fn() -> bool,
    in_time: impl Fn() -> bool,
    mut wait: impl FnMut(),
) -> Result<T> {
    let mut retries = 2;
    loop {
        ensure!(in_time(), "camera setup timed out");
        ensure!(shown(), "unlock prompt closed or unavailable");
        ensure!(in_time(), "camera setup timed out");
        let error = match open() {
            Ok(cam) => return Ok(cam),
            Err(e) => e,
        };
        let errno = match error.downcast_ref::<rscam::Error>() {
            Some(rscam::Error::Io(e)) => e.raw_os_error(),
            _ => error
                .downcast_ref::<std::io::Error>()
                .and_then(|e| e.raw_os_error()),
        };
        if retries == 0
            || !in_time()
            || !matches!(
                errno,
                Some(
                    libc::EBUSY
                        | libc::EAGAIN
                        | libc::EIO
                        | libc::ENODEV
                        | libc::ENOENT
                        | libc::EINTR
                )
            )
        {
            return Err(error);
        }
        eprintln!("Transient camera failure: {error:#}; retrying");
        retries -= 1;
        wait();
    }
}
fn camera(path: &str) -> Result<rscam::Camera> {
    let mut c = rscam::new(path).context("camera open failed")?;
    c.start(&rscam::Config {
        interval: (1, 30),
        resolution: (640, 480),
        format: b"MJPG",
        nbuffers: 2,
        ..Default::default()
    })
    .context("camera stream start failed")?;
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
struct Alarm;
impl Alarm {
    fn arm(seconds: u32) -> Self {
        unsafe {
            libc::alarm(seconds);
        }
        Self
    }
}
impl Drop for Alarm {
    fn drop(&mut self) {
        unsafe {
            libc::alarm(0);
        }
    }
}
impl Engine {
    pub fn calibrate(&mut self, anchor: &Face, desktop: &Desktop) -> Result<Zeroizing<Angles>> {
        ensure!(!desktop.locked()?);
        let mut guide = Guide::default();
        let _watchdog = Alarm::arm(52);
        let camera = camera(DEVICE)?;
        for (stage, prompt) in [
            "Look straight ahead.",
            "Turn slightly to either side and hold.",
            "Turn slightly to the opposite side and hold.",
        ]
        .into_iter()
        .enumerate()
        {
            println!("{}/3: {prompt}", stage + 1);
            let start = now();
            let mut hint = start + 2400;
            let mut next_check = start;
            while guide.stage == stage {
                let ms = now();
                ensure!(ms-start<15000,"Not enough consistent matching samples in pose {}. Try better front lighting and a smaller turn. Nothing saved.",stage+1);
                if ms >= next_check {
                    ensure!(!desktop.locked()?, "Calibration cancelled: desktop locked");
                    next_check = ms + 250;
                }
                let frame = camera.capture()?;
                let sample = self.read(&frame)?;
                let ms = now();
                ensure!(ms - start < 15000, "Pose timeout. Nothing saved.");
                let count = guide.batch.samples.len();
                guide.push(anchor, sample, ms);
                if guide.stage != stage {
                    println!("8/8 complete");
                    break;
                }
                let n = guide.batch.samples.len();
                if n > count {
                    println!("{n}/8 - hold still");
                    hint = ms + 2000;
                }
                if ms >= hint {
                    println!(
                        "{}",
                        match sample {
                            None => "Only one face should be visible. Check lighting and distance.",
                            Some((_, y)) if stage > 0 && y.abs() < 0.12 => "Turn a little more.",
                            Some((_, y))
                                if stage > 0 && guide.side != 0 && y * (guide.side as f32) < 0. =>
                                "Turn to the other side.",
                            _ if stage > 0 => "Turn a little less and keep both eyes visible.",
                            _ => "Face the camera directly in even light.",
                        }
                    );
                    hint = ms + 2000;
                }
            }
        }
        Ok(guide.poses)
    }
    pub fn capture(&mut self, reference: Option<&Face>) -> Result<Face> {
        self.capture_inner(reference, None, false, None)
    }
    pub fn verify(
        &mut self,
        reference: &Face,
        angles: Option<&Angles>,
        interactive: bool,
    ) -> Result<()> {
        self.capture_inner(Some(reference), angles, interactive, None)
            .map(|_| ())
    }
    pub fn verify_prompt(
        &mut self,
        reference: &Face,
        angles: Option<&Angles>,
        shown: &dyn Fn() -> bool,
    ) -> Result<()> {
        self.capture_inner(Some(reference), angles, false, Some(shown))
            .map(|_| ())
    }
    fn capture_inner(
        &mut self,
        reference: Option<&Face>,
        angles: Option<&Angles>,
        interactive: bool,
        prompt: Option<&dyn Fn() -> bool>,
    ) -> Result<Face> {
        let mut report = Report::default();
        let start = now();
        let mut batch = Batch::default();
        let mut scan = Scan::default();
        let end = now() + if reference.is_some() { 6000 } else { 12000 };
        // A wedged V4L2 driver must not leave the service armed with stale frames.
        let _alarm = Alarm::arm(16);
        let cam = match prompt {
            Some(shown) => open_for_prompt(
                || camera(DEVICE),
                shown,
                || now() < end,
                || sleep(Duration::from_millis(180)),
            )?,
            None => camera(DEVICE)?,
        };
        let background = prompt.is_some();
        if background {
            println!("Camera stream started in {} ms", now() - start);
        }
        let mut first = true;
        while now() < end {
            if let Some(shown) = prompt {
                ensure!(shown(), "unlock prompt closed or unavailable");
            }
            let frame = cam.capture().context("camera frame capture failed")?;
            if background && first {
                println!("First camera frame in {} ms", now() - start);
                first = false;
            }
            let sample = self.read(&frame).context("frame processing failed")?;
            if now() >= end {
                break;
            }
            if let Some(r) = reference {
                let ready = scan.front == 3;
                let identity = interactive && scan.identity(r, &sample, angles);
                let success = scan.step(r, sample, angles);
                if interactive {
                    if report.frames == 0 {
                        println!("First processed frame: {} ms", now() - start);
                    }
                    report.observe(&scan, sample.is_some(), identity);
                    if !ready && scan.front == 3 {
                        println!("Turn slightly left or right now and hold.");
                    }
                    if ready && scan.front != 3 {
                        println!("Lost match. Look straight again.");
                    }
                }
                if success {
                    return Ok(*r);
                }
            } else if let Some(f) = batch.timed(sample, now()) {
                return Ok(f);
            }
        }
        if interactive {
            println!("Scan: {} frames | clear face {} | identity passed {} | best straight {}/3 | best turn {}/3",report.frames,report.faces,report.identities,report.straight,report.turned);
            anyhow::bail!("{}", report.reason());
        }
        anyhow::bail!("no match or insufficient motion")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_deadline_during_prompt_read_or_backoff_blocks_open() {
        for expire_during_read in [true, false] {
            let clock = std::cell::Cell::new(5999);
            let mut opens = 0;
            let result: Result<()> = open_for_prompt(
                || {
                    opens += 1;
                    Err(std::io::Error::from_raw_os_error(libc::EBUSY).into())
                },
                || {
                    if expire_during_read {
                        clock.set(6000);
                    }
                    true
                },
                || clock.get() < 6000,
                || clock.set(6001),
            );
            assert!(result.is_err());
            assert_eq!(opens, if expire_during_read { 0 } else { 1 });
        }
    }
    #[test]
    fn camera_retry_is_bounded_and_cancelable() {
        let mut calls = 0;
        let busy = || anyhow::Error::from(std::io::Error::from_raw_os_error(libc::EBUSY));
        let result: Result<()> = open_for_prompt(
            || {
                calls += 1;
                Err(busy())
            },
            || true,
            || true,
            || {},
        );
        assert!(result.is_err());
        assert_eq!(calls, 3);
        let mut attempts = 0;
        let result = open_for_prompt(
            || {
                attempts += 1;
                if attempts == 1 {
                    Err(busy())
                } else {
                    Ok(42)
                }
            },
            || true,
            || true,
            || {},
        );
        assert_eq!(result.unwrap(), 42);
        let shown = std::cell::Cell::new(true);
        let result: Result<()> = open_for_prompt(
            || {
                calls += 1;
                Err(busy())
            },
            || shown.get(),
            || true,
            || shown.set(false),
        );
        assert!(result.is_err());
        assert_eq!(calls, 4);
        assert!(open_for_prompt(|| Ok(()), || false, || true, || {}).is_err());
    }
    #[test]
    fn non_camera_identifies_stream_stage() {
        let err = camera("/dev/null").err().unwrap();
        assert_eq!(err.to_string(), "camera stream start failed");
    }
    #[test]
    fn missing_device_identifies_open_stage() {
        let err = camera("/dev/null/not-a-camera").err().unwrap();
        assert_eq!(err.to_string(), "camera open failed");
    }
    #[test]
    fn guide_collects_both_directions_in_either_order() {
        let mut a = [0.; 128];
        a[0] = 1.;
        for sign in [-1., 1.] {
            let mut guide = Guide::default();
            for i in 0..8 {
                guide.push(&a, Some((a, 0.)), i * 200);
            }
            assert_eq!(guide.stage, 1);
            for i in 8..24 {
                guide.push(&a, Some((a, sign * 0.16)), i * 200);
            }
            assert_eq!(guide.stage, 2);
            for i in 24..32 {
                guide.push(&a, Some((a, -sign * 0.16)), i * 200);
            }
            assert_eq!(guide.stage, 3);
            assert_eq!(*guide.poses, [a; 3]);
        }
    }
    #[test]
    fn matching_uses_only_corresponding_pose() {
        let mut a = [0.; 128];
        a[0] = 1.;
        let mut right = [0.; 128];
        right[0] = 0.6;
        right[1] = 0.8;
        let mut side = [0.; 128];
        side[0] = 0.28;
        side[1] = 0.96;
        let refs = [a, a, right];
        let mut scan = Scan::default();
        assert!(!scan.identity(&a, &Some((side, 0.16)), Some(&refs)));
        for _ in 0..3 {
            assert!(!scan.step(&a, Some((a, 0.)), Some(&refs)));
        }
        assert!(!scan.identity(&a, &Some((side, -0.16)), Some(&refs)));
        assert!(!scan.identity(&a, &Some((side, 0.16)), None));
        assert!(!scan.step(&a, Some((side, 0.16)), Some(&refs)));
        assert!(!scan.step(&a, Some((side, 0.16)), Some(&refs)));
        assert!(scan.step(&a, Some((side, 0.16)), Some(&refs)));
        let mut scan = Scan::default();
        for y in [0., 0., 0., 0.16] {
            assert!(!scan.step(&a, Some((a, y)), Some(&refs)));
        }
        assert!(!scan.step(&a, None, Some(&refs)));
        for _ in 0..3 {
            assert!(!scan.step(&a, Some((side, 0.16)), Some(&refs)));
        }
    }
    #[test]
    fn spaced_pose_samples() {
        let mut a = [0.; 128];
        a[0] = 1.;
        let mut b = [0.; 128];
        b[1] = 1.;
        let mut group = PoseBatch::default();
        for ms in 0..200 {
            assert!(group.take(&a, Some((a, 0.)), 0, ms).is_none());
        }
        assert_eq!(group.samples.len(), 1);
        assert!(group.take(&a, Some((b, 0.)), 0, 200).is_none());
        assert!(group.samples.is_empty());
        for x in [0., -0.18, 0.5] {
            assert!(group.take(&a, Some((a, x)), 1, 400).is_none());
            assert!(group.samples.is_empty());
        }
        for i in 0..7 {
            assert!(group.take(&a, Some((a, 0.16)), 1, 600 + 200 * i).is_none());
        }
        assert_eq!(group.take(&a, Some((a, 0.16)), 1, 2000), Some(a));
    }
    #[test]
    fn diagnostic_stages() {
        let mut a = [0.; 128];
        a[0] = 1.;
        let mut b = [0.; 128];
        b[1] = 1.;
        let mut scan = Scan::default();
        let mut report = Report::default();
        for (sample, expected) in [
            (None, "No clear"),
            (Some((b, 0.)), "No identity"),
            (Some((a, 0.18)), "Face forward"),
            (Some((a, 0.)), "Face forward"),
            (Some((a, 0.)), "Face forward"),
            (Some((a, 0.)), "Turn"),
            (Some((a, 0.16)), "Turn"),
            (None, "Turn"),
        ] {
            assert!(!scan.accept(&a, sample));
            report.observe(&scan, sample.is_some(), scan.identity(&a, &sample, None));
            assert!(report.reason().starts_with(expected));
        }
        assert_eq!(
            (
                report.frames,
                report.faces,
                report.identities,
                report.straight,
                report.turned
            ),
            (8, 6, 5, 3, 1)
        );
    }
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
    fn enrollment_does_not_count_burst_frames() {
        let mut a = [0.; 128];
        a[0] = 1.;
        let mut batch = Batch::default();
        for ms in 0..1000 {
            assert!(batch.timed(Some((a, 0.)), ms).is_none());
        }
        assert_eq!(batch.timed(Some((a, 0.)), 1000), Some(a));
    }
    #[test]
    fn absent_device() {
        assert!(camera("/dev/no-such-camera").is_err());
    }
}
