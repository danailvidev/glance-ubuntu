use super::*;
#[derive(Default)]
pub(super) struct Preview {
    bgra: Vec<u8>,
    w: usize,
    h: usize,
    bounds: Option<[f64; 3]>,
    dark: bool,
    pub(super) count: i32,
}
impl Preview {
    pub(super) fn update(&mut self, bgr: &[u8], w: usize, h: usize) {
        self.w = w;
        self.h = h;
        self.bounds = None;
        self.dark = false;
        self.bgra.clear();
        self.bgra.reserve(w * h * 4);
        for row in bgr.chunks_exact(3 * w) {
            for px in row.rchunks_exact(3) {
                self.bgra.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
    }
    pub(super) fn track(&mut self, p: &[f32]) {
        let x = self.w as f64 - (p[0] + p[2] / 2.) as f64;
        let y = (p[1] + p[3] / 2.) as f64;
        let r = p[2].max(p[3]) as f64 * 0.68;
        self.bounds = Some([x, y, r]);
        let mut sum = 0u64;
        let mut count = 0;
        let d = r * 0.45;
        for j in ((y - d) as usize..((y + d).ceil() as usize).min(self.h)).step_by(3) {
            for i in ((x - d) as usize..((x + d).ceil() as usize).min(self.w)).step_by(3) {
                let b = &self.bgra[4 * (j * self.w + i)..];
                sum += (b[0] as u64 * 11 + b[1] as u64 * 59 + b[2] as u64 * 30) / 100;
                count += 1;
            }
        }
        self.dark = count > 0 && sum < 60 * count;
    }
}
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
enum Phase {
    Off,
    Preview,
    Verify,
    Poses,
    Final,
    Review,
    Done,
    Retry,
}
struct Flow {
    phase: Phase,
    check: bool,
    scan: Scan,
    guide: Guide,
    deadline: i64,
    sequence: i64,
    matched: bool,
    problem: &'static str,
}
impl Flow {
    fn new(check: bool) -> Self {
        Self {
            phase: Phase::Off,
            check,
            scan: Scan::default(),
            guide: Guide::default(),
            deadline: 0,
            sequence: 0,
            matched: false,
            problem: "",
        }
    }
    fn live(&self) -> bool {
        matches!(
            self.phase,
            Phase::Preview | Phase::Verify | Phase::Poses | Phase::Final
        )
    }
    fn preview(&mut self, ms: i64) {
        *self = Self::new(self.check);
        self.phase = Phase::Preview;
        self.deadline = ms + 60000;
    }
    fn begin(&mut self, ms: i64) {
        self.phase = Phase::Verify;
        self.deadline = ms + 30000;
        self.sequence = ms;
    }
    fn fail(&mut self, reason: &'static str) {
        *self = Self::new(self.check);
        self.phase = Phase::Retry;
        self.problem = reason;
    }
    fn feed(&mut self, anchor: &Face, existing: Option<&Angles>, sample: Sample, ms: i64) {
        if !self.live() {
            return;
        }
        if ms >= self.deadline {
            self.fail("Time ran out. Try even front lighting.");
            return;
        }
        if self.phase == Phase::Poses {
            let before = self.guide.stage;
            self.matched = Scan::default().identity(anchor, &sample, None);
            self.guide.push(anchor, sample, ms);
            if self.guide.stage != before {
                self.deadline = ms + 30000;
                if self.guide.stage == 3 {
                    self.phase = Phase::Final;
                    self.sequence = ms;
                }
            }
            return;
        }
        let angles = if self.check {
            existing
        } else if self.phase == Phase::Final {
            Some(&*self.guide.poses)
        } else {
            None
        };
        if ms - self.sequence >= 6000 {
            self.scan = Scan::default();
            self.sequence = ms;
        }
        self.matched = self.scan.identity(anchor, &sample, angles);
        if self.phase == Phase::Preview {
            return;
        }
        if self.scan.step(anchor, sample, angles) {
            self.scan = Scan::default();
            self.deadline = ms + 30000;
            self.phase = if self.check {
                Phase::Done
            } else if self.phase == Phase::Verify {
                Phase::Poses
            } else {
                Phase::Review
            };
        } else if self.scan.front == 0 {
            self.sequence = ms;
        }
    }
}
use cairo::{Context as Pen, FontSlant, FontWeight, Format, ImageSurface};
use std::f64::consts::{PI, TAU};
const W: i32 = 928;
const H: i32 = 568;
const BG: u32 = 0x10191e;
const INK: u32 = 0xf5f8f6;
const MUTED: u32 = 0xaac0c3;
const MINT: u32 = 0x69edc1;
const DIM: u32 = 0x31434b;
fn canvas() -> Result<ImageSurface> {
    Ok(ImageSurface::create(Format::Rgb24, W, H)?)
}
fn color(p: &Pen, c: u32) {
    p.set_source_rgb(
        (c >> 16) as f64 / 255.,
        ((c >> 8) & 255) as f64 / 255.,
        (c & 255) as f64 / 255.,
    )
}
fn rect(p: &Pen, x: f64, y: f64, w: f64, h: f64, r: f64) {
    p.new_sub_path();
    for (i, (a, b)) in [
        (x + w - r, y + r),
        (x + w - r, y + h - r),
        (x + r, y + h - r),
        (x + r, y + r),
    ]
    .into_iter()
    .enumerate()
    {
        p.arc(a, b, r, (i as f64 - 1.) * PI / 2., i as f64 * PI / 2.);
    }
    p.close_path()
}
fn text(p: &Pen, s: &str, x: f64, y: f64, size: f64, c: u32, bold: bool) -> Result<()> {
    color(p, c);
    p.select_font_face(
        "Ubuntu Sans",
        FontSlant::Normal,
        if bold {
            FontWeight::Bold
        } else {
            FontWeight::Normal
        },
    );
    p.set_font_size(size);
    p.move_to(x, y);
    p.show_text(s)?;
    Ok(())
}
fn tick(p: &Pen, x: f64, y: f64, r: f64) -> Result<()> {
    p.move_to(x - r, y);
    p.line_to(x - r * 0.25, y + r * 0.65);
    p.line_to(x + r, y - r * 0.65);
    p.stroke()?;
    Ok(())
}
impl Flow {
    fn cue(&self, view: &Preview) -> &'static str {
        match self.phase {
            Phase::Off => {
                return if self.check {
                    "Check your face"
                } else {
                    "Set up your angles"
                }
            }
            Phase::Done => {
                return if self.check {
                    "Face verified"
                } else {
                    "Calibration saved"
                }
            }
            Phase::Retry => return "Try again",
            Phase::Review => return "Ready to save",
            _ => (),
        }
        if view.count > 1 {
            return "One person only";
        }
        let Some([x, y, r]) = view.bounds else {
            return "Find the camera";
        };
        if self.scan.front == 3 {
            return if self.scan.turned != 0 {
                "Hold that turn"
            } else {
                "Turn slightly"
            };
        }
        if r < 70. {
            return "Move closer";
        }
        if r > 235. {
            return "Move back a little";
        }
        if (x - view.w as f64 / 2.).abs() > 105. || (y - view.h as f64 / 2.).abs() > 92. {
            return "Move to the center";
        }
        if view.dark && !self.matched {
            return "Add light in front";
        }
        if self.phase == Phase::Preview {
            return if self.matched {
                "You’re in view"
            } else {
                "Face the camera"
            };
        }
        if self.phase == Phase::Poses {
            return match self.guide.stage {
                0 => "Look straight ahead",
                1 if self.guide.side == 0 => "Turn either way",
                _ if self.guide.side < 0 => "Turn slightly right",
                _ => "Turn slightly left",
            };
        }
        if self.matched && self.scan.front == 0 {
            "Face the lens"
        } else if self.matched {
            "Hold steady"
        } else {
            "Look straight ahead"
        }
    }
    fn hint(&self, cue: &str) -> (&str, &str) {
        match self.phase {
            Phase::Off => {
                if self.check {
                    (
                        "Preview your position, then verify",
                        "your face without unlocking.",
                    )
                } else {
                    (
                        "Verify your face, then capture three",
                        "angles for more reliable recognition.",
                    )
                }
            }
            Phase::Done => {
                if self.check {
                    (
                        "Your face and head turn matched.",
                        "No settings were changed.",
                    )
                } else {
                    (
                        "Glance will use your new angles",
                        "on the next unlock attempt.",
                    )
                }
            }
            Phase::Review => (
                "Save the three encrypted profiles?",
                "Your original enrollment stays intact.",
            ),
            Phase::Retry => (self.problem, "Try again when ready."),
            _ => match cue {
                "Find the camera" => ("Keep your whole face in view.", "Check the webcam shutter."),
                "One person only" => (
                    "Only your face should be visible.",
                    "Wait for the other person to leave.",
                ),
                "Move closer" | "Move back a little" | "Move to the center" => (
                    "Keep both eyes and your chin visible.",
                    "Look at the lens, not the screen.",
                ),
                "Add light in front" => (
                    "Your face looks dark. Face a window",
                    "or put a lamp behind the screen.",
                ),
                _ if self.phase == Phase::Preview => (
                    "Amber means a face is in view.",
                    "Start when the circle stays green.",
                ),
                _ if self.phase == Phase::Poses => (
                    "Keep both eyes visible. Hold while",
                    "the ring fills, then follow the next cue.",
                ),
                _ if self.scan.front == 3 => (
                    "Turn a little to either side and hold.",
                    "Keep both eyes in the circle.",
                ),
                "Face the lens" => (
                    "Turn back toward the camera.",
                    "Keep your head facing forward.",
                ),
                _ if !self.matched => (
                    "Not matched yet. Face the lens",
                    "and avoid light behind you.",
                ),
                _ => ("Keep looking at the lens.", "Wait for the turn prompt."),
            },
        }
    }
    fn action(&self) -> &'static str {
        match self.phase {
            Phase::Off => "Open camera",
            Phase::Retry => "Try again",
            Phase::Preview => "Start verification",
            Phase::Review => "Save calibration",
            Phase::Done => "Done",
            _ => "Stop scan",
        }
    }
    fn progress(&self) -> f64 {
        match self.phase {
            Phase::Poses => self.guide.batch.samples.len() as f64 / 8.,
            Phase::Verify | Phase::Final => {
                (self.scan.front as f64 + self.scan.turned.abs() as f64) / 6.
            }
            Phase::Done | Phase::Review => 1.,
            _ => 0.,
        }
    }
}
fn draw(surface: &ImageSurface, f: &Flow, view: &Preview, ms: i64, hover: bool) -> Result<()> {
    let p = &Pen::new(surface)?;
    p.set_line_cap(cairo::LineCap::Round);
    color(p, BG);
    p.paint()?;
    color(p, MINT);
    p.set_line_width(2.7);
    p.move_to(30., 36.);
    p.curve_to(40., 21., 54., 21., 64., 36.);
    p.curve_to(54., 51., 40., 51., 30., 36.);
    p.stroke()?;
    p.arc(47., 36., 5., 0., TAU);
    p.fill()?;
    text(p, "Glance", 74., 44., 23., INK, true)?;
    text(
        p,
        if f.check {
            "Face check"
        } else {
            "Face calibration"
        },
        164.,
        43.,
        16.,
        MUTED,
        false,
    )?;
    color(p, if f.live() { MINT } else { MUTED });
    p.arc(785., 36., 4., 0., TAU);
    p.fill()?;
    text(
        p,
        if f.live() { "Camera on" } else { "Camera off" },
        798.,
        42.,
        15.,
        MUTED,
        false,
    )?;
    p.save()?;
    rect(p, 28., 72., 468., 468., 24.);
    p.clip();
    color(p, 0x1c2a30);
    p.paint()?;
    let (mut x, mut y, mut r) = (262., 306., 146.);
    if f.live() && view.w > 0 {
        let image = ImageSurface::create_for_data(
            view.bgra.clone(),
            Format::Rgb24,
            view.w as i32,
            view.h as i32,
            4 * view.w as i32,
        )?;
        let z = 468. / view.w.min(view.h) as f64;
        let ox = 262. - view.w as f64 * z / 2.;
        let oy = 306. - view.h as f64 * z / 2.;
        p.save()?;
        p.translate(ox, oy);
        p.scale(z, z);
        p.set_source_surface(&image, 0., 0.)?;
        p.paint()?;
        p.restore()?;
        if let Some([a, b, d]) = view.bounds {
            x = ox + z * a;
            y = oy + z * b;
            r = (d * z).clamp(74., 218.);
        }
        p.set_fill_rule(cairo::FillRule::EvenOdd);
        p.rectangle(28., 72., 468., 468.);
        p.new_sub_path();
        p.arc(x, y, r, 0., TAU);
        p.set_source_rgba(0.02, 0.07, 0.09, 0.52);
        p.fill()?;
    } else {
        color(p, 0x22343a);
        p.arc(x, y, r, 0., TAU);
        p.fill()?;
        color(p, MINT);
        p.set_line_width(6.);
        if matches!(f.phase, Phase::Review | Phase::Done) {
            tick(p, x, y, 45.)?
        } else {
            for dx in [-1., 1.] {
                p.move_to(x + dx * 27., y - 25.);
                p.line_to(x + dx * 27., y - 10.);
                p.stroke()?;
            }
            p.move_to(x - 31., y + 24.);
            p.curve_to(x - 12., y + 43., x + 12., y + 43., x + 31., y + 24.);
            p.stroke()?;
            p.set_line_width(2.);
            color(p, 0x49666c);
            for n in 0..48 {
                let t = n as f64 * TAU / 48.;
                p.move_to(x + 159. * t.cos(), y + 159. * t.sin());
                p.line_to(x + 165. * t.cos(), y + 165. * t.sin());
            }
            p.stroke()?;
        }
    }
    p.set_line_width(3.);
    color(
        p,
        if !f.live() {
            DIM
        } else if f.matched {
            MINT
        } else if view.bounds.is_some() {
            0xffc674
        } else {
            INK
        },
    );
    p.arc(x, y, r, 0., TAU);
    p.stroke()?;
    if f.progress() > 0. {
        color(p, MINT);
        p.set_line_width(8.);
        p.arc(x, y, r + 7., -PI / 2., -PI / 2. + TAU * f.progress());
        p.stroke()?;
    }
    if f.live() {
        p.set_source_rgba(0.02, 0.06, 0.08, 0.84);
        rect(p, 46., 90., 80., 32., 16.);
        p.fill()?;
        text(
            p,
            &format!("{} sec", ((f.deadline - ms).max(0) + 999) / 1000),
            61.,
            112.,
            14.,
            INK,
            true,
        )?;
    }
    p.restore()?;
    let cue = f.cue(view);
    let (line1, line2) = f.hint(cue);
    let left = 536.;
    let done = matches!(f.phase, Phase::Review | Phase::Done);
    let stage = match f.phase {
        Phase::Poses => 1 + f.guide.stage,
        Phase::Final => 4,
        _ if done => 5,
        _ => 0,
    };
    let steps = if f.check { 1 } else { 5 };
    let width = 360. / steps as f64;
    for i in 0..steps {
        color(p, if i < stage { MINT } else { DIM });
        rect(p, left + i as f64 * width, 101., width - 6., 5., 2.5);
        p.fill()?;
        if i == stage && f.progress() > 0. {
            color(p, MINT);
            rect(
                p,
                left + i as f64 * width,
                101.,
                (width - 6.) * f.progress(),
                5.,
                2.5,
            );
            p.fill()?;
        }
    }
    let title = if done {
        "COMPLETE".to_string()
    } else if matches!(f.phase, Phase::Off | Phase::Preview | Phase::Retry) {
        "SETUP".into()
    } else {
        format!(
            "{} / {}     {}",
            stage + 1,
            steps,
            ["VERIFY", "FRONT", "FIRST SIDE", "OTHER SIDE", "FINAL CHECK"][stage]
        )
    };
    text(p, &title, left, 145., 14., MINT, true)?;
    text(p, cue, left, 206., 34., INK, true)?;
    text(p, line1, left, 247., 18., MUTED, false)?;
    text(p, line2, left, 274., 18., MUTED, false)?;
    let note = match f.phase {
        Phase::Preview if f.matched => "Identity matched".into(),
        Phase::Preview if view.bounds.is_some() => "Face detected  ·  Not matched".into(),
        Phase::Poses => format!("{} of 8 samples", f.guide.batch.samples.len()),
        Phase::Verify | Phase::Final if f.scan.front == 3 => {
            format!("Turn   ·   {} of 3", f.scan.turned.abs())
        }
        Phase::Verify | Phase::Final => format!("Straight   ·   {} of 3", f.scan.front),
        _ => String::new(),
    };
    text(p, &note, left, 330., 16., MINT, true)?;
    let stop = f.live() && f.phase != Phase::Preview;
    color(
        p,
        match (stop, hover) {
            (true, true) => 0x425760,
            (true, false) => DIM,
            (false, true) => 0x9dfada,
            _ => MINT,
        },
    );
    rect(p, left, 383., 354., 54., 14.);
    p.fill()?;
    let label = f.action();
    p.set_font_size(18.);
    let tw = p.text_extents(label)?.x_advance();
    text(
        p,
        label,
        left + (354. - tw) / 2.,
        417.,
        18.,
        if stop { INK } else { BG },
        true,
    )?;
    text(p, "Esc to close", left, 471., 15., MUTED, false)?;
    text(
        p,
        "Local processing  ·  No photos saved",
        left,
        523.,
        15.,
        MUTED,
        false,
    )?;
    Ok(())
}
use sdl2::{event::Event, keyboard::Keycode, mouse::MouseButton, pixels::PixelFormatEnum};
fn over(x: i32, y: i32) -> bool {
    (536..890).contains(&x) && (383..437).contains(&y)
}
fn video_error(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("Glance window: {e}")
}
pub fn run(
    engine: &mut Engine,
    desktop: &Desktop,
    anchor: &Face,
    existing: Option<&Angles>,
    check: bool,
    save: impl Fn(&Angles) -> Result<()>,
) -> Result<()> {
    let sdl = sdl2::init().map_err(video_error)?;
    let video = sdl.video().map_err(video_error)?;
    let window = video
        .window(
            if check {
                "Glance — Face check"
            } else {
                "Glance — Face calibration"
            },
            W as u32,
            H as u32,
        )
        .position_centered()
        .build()
        .map_err(video_error)?;
    let mut display = window
        .into_canvas()
        .software()
        .build()
        .map_err(video_error)?;
    let maker = display.texture_creator();
    let mut texture = maker
        .create_texture_streaming(PixelFormatEnum::ARGB8888, W as u32, H as u32)
        .map_err(video_error)?;
    let mut events = sdl.event_pump().map_err(video_error)?;
    let mut surface = canvas()?;
    let mut view = Preview::default();
    let mut f = Flow::new(check);
    let mut cam = None;
    let mut next_lock_check = 0;
    let mut ready_at = 0;
    loop {
        let ms = now();
        if ms >= next_lock_check {
            ensure!(!desktop.locked()?, "Closed: desktop locked");
            next_lock_check = ms + 200;
        }
        let mut click = false;
        for event in events.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => return Ok(()),
                Event::KeyDown {
                    keycode: Some(Keycode::Return | Keycode::Space),
                    repeat: false,
                    ..
                } if f.phase != Phase::Review => click = true,
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } if over(x, y) => click = true,
                Event::Window {
                    win_event: sdl2::event::WindowEvent::Minimized,
                    ..
                } if f.live() => return Ok(()),
                _ => (),
            }
        }
        if click && ms >= ready_at {
            ready_at = ms + 350;
            match f.phase {
                Phase::Off | Phase::Retry => {
                    ensure!(!desktop.locked()?);
                    let _guard = Alarm::arm(8);
                    match camera(DEVICE) {
                        Ok(device) => {
                            cam = Some(device);
                            f.preview(now());
                        }
                        Err(_) => f.fail("Camera unavailable. Close other apps."),
                    }
                }
                Phase::Preview => f.begin(ms),
                Phase::Review => {
                    ensure!(!desktop.locked()?);
                    if save(&f.guide.poses).is_ok() {
                        f.phase = Phase::Done;
                    } else {
                        f.fail("Could not confirm the save.");
                    }
                }
                Phase::Done => return Ok(()),
                _ => {
                    f = Flow::new(check);
                }
            }
        }
        if f.live() {
            let _guard = Alarm::arm(8);
            let device = cam.as_ref().context("missing camera")?;
            let result = device
                .capture()
                .map_err(anyhow::Error::from)
                .and_then(|frame| engine.analyze(&frame, Some(&mut view)));
            match result {
                Ok(sample) => f.feed(anchor, existing, sample, now()),
                Err(_) => f.fail("Camera interrupted. Try again."),
            }
            if f.phase == Phase::Review {
                ready_at = now() + 700;
            }
        }
        if !f.live() {
            cam = None;
            view = Preview::default();
        }
        let mouse = events.mouse_state();
        draw(&surface, &f, &view, now(), over(mouse.x(), mouse.y()))?;
        surface.flush();
        texture
            .update(None, &surface.data()?, W as usize * 4)
            .map_err(video_error)?;
        display.copy(&texture, None, None).map_err(video_error)?;
        display.present();
        if !f.live() {
            sleep(Duration::from_millis(40));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mirror_and_lighting() {
        let mut f = Preview::default();
        f.update(&[255, 0, 0, 255, 255, 255], 2, 1);
        assert_eq!(&f.bgra[..3], &[255, 255, 255]);
        assert_eq!(&f.bgra[4..7], &[255, 0, 0]);
        f.track(&[0., 0., 1., 1.]);
        assert_eq!(f.bounds.unwrap()[0], 1.5);
        assert!(f.dark);
    }
    #[test]
    #[ignore]
    fn live_pipeline_fixture() -> Result<()> {
        let jpg = fs::read(Path::new(&std::env::var("SAMPLES")?).join("glance-a.jpg"))?;
        let mut engine = Engine::new()?;
        let mut preview = Preview::default();
        let face = engine.analyze(&jpg, Some(&mut preview))?;
        assert!(face.is_some() && preview.bounds.is_some());
        assert_eq!(preview.count, 1);
        let mut flow = Flow::new(false);
        let mut surface = canvas()?;
        for (phase, file) in [
            (Phase::Off, "off"),
            (Phase::Verify, "verify"),
            (Phase::Poses, "side"),
            (Phase::Review, "review"),
        ] {
            flow.phase = phase;
            flow.matched = true;
            flow.scan.front = 3;
            flow.deadline = 30000;
            if phase == Phase::Poses {
                flow.guide.stage = 1;
                flow.guide.batch.samples = vec![[0.; 128]; 3];
            }
            draw(&surface, &flow, &preview, 2000, false)?;
            surface.flush();
            assert!(surface.data()?.iter().any(|b| *b != 0));
            if let Ok(folder) = std::env::var("GLANCE_TEST_RENDER") {
                surface.write_to_png(&mut fs::File::create(
                    Path::new(&folder).join(format!("glance-{file}.png")),
                )?)?;
            }
        }
        Ok(())
    }
    #[test]
    fn no_automatic_capture_or_save() {
        let mut f = Flow::new(false);
        let mut a = [0.; 128];
        a[0] = 1.;
        let mut ms = 0;
        let mut feed = |flow: &mut Flow, y: f32| {
            ms += 210;
            flow.feed(&a, None, Some((a, y)), ms);
        };
        for y in [0., 0., 0., 0.17, 0.17, 0.17] {
            feed(&mut f, y);
        }
        assert_eq!(f.phase, Phase::Off);
        f.preview(0);
        feed(&mut f, 0.);
        assert_eq!(f.phase, Phase::Preview);
        f.begin(1500);
        for y in [0., 0., 0., 0.17, 0.17, 0.17] {
            feed(&mut f, y);
        }
        assert_eq!(f.phase, Phase::Poses);
        for y in [0., -0.18, 0.18] {
            for _ in 0..8 {
                feed(&mut f, y);
            }
        }
        assert_eq!(f.phase, Phase::Final);
        for y in [0., 0., 0., 0.17, 0.17, 0.17] {
            feed(&mut f, y);
        }
        assert_eq!(f.phase, Phase::Review);
        assert!(!f.live());
    }
    #[test]
    fn stale_and_unmatched_scans_never_advance() {
        let mut f = Flow::new(true);
        let mut a = [0.; 128];
        a[0] = 1.;
        f.preview(0);
        f.begin(20);
        for ms in 21..24 {
            f.feed(&a, None, Some((a, 0.)), ms);
        }
        for ms in 7000..7004 {
            f.feed(&a, None, Some((a, 0.18)), ms);
        }
        assert_eq!(f.phase, Phase::Verify);
        f.feed(&a, None, None, 40000);
        assert_eq!(f.phase, Phase::Retry);
        assert!(!f.live());
    }
    #[test]
    fn feedback() {
        let mut f = Flow::new(false);
        f.preview(0);
        let mut p = Preview::default();
        assert_eq!(f.cue(&p), "Find the camera");
        p.count = 2;
        assert_eq!(f.cue(&p), "One person only");
        p.count = 1;
        p.bounds = Some([320., 240., 140.]);
        p.w = 640;
        p.h = 480;
        p.dark = true;
        assert_eq!(f.cue(&p), "Add light in front");
        p.dark = false;
        f.begin(0);
        f.scan.front = 3;
        assert_eq!(f.cue(&p), "Turn slightly");
    }
}
