//! Every screen in a small window, with long names and paths: nothing may be cut off where it
//! can't be scrolled to. Each is drawn without a window or a GPU, as the shell draws it.
//!
//! `LAUNCHER_SHOTS=<folder>` also saves a picture of each (a small software rasterizer).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use egui::{Pos2, Rect, Ui, Vec2};

use crate::ui::theme::{self, Theme};

/// The window's least size (`shell::MIN_SIZE`), the size in the first report, and others.
pub(crate) const SIZES: [(f32, f32); 5] = [
    (320.0, 200.0),
    (480.0, 330.0),
    (560.0, 380.0),
    (900.0, 420.0),
    (1280.0, 820.0),
];

/// App data of the tests' own, never the person's: opening a tool adds it to the recent list.
fn use_test_data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("launcher-ui-tests-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        std::env::set_var("LAUNCHER_DATA_DIR", &d);
        d
    })
    .clone()
}

/// A window's content, drawn frame after frame at one size.
pub(crate) struct Screen {
    pub ctx: egui::Context,
    size: Vec2,
    textures: BTreeMap<egui::TextureId, egui::ColorImage>,
    time: f64,
}

/// A piece of text on the screen: what it says, where it is and what it shows through.
#[derive(Debug)]
struct Word {
    text: String,
    at: Rect,
    clip: Rect,
}

/// What one frame drew.
pub(crate) struct Shown {
    size: Vec2,
    shapes: Vec<egui::epaint::ClippedShape>,
}

impl Screen {
    pub fn new(size: (f32, f32)) -> Screen {
        use_test_data_dir();
        let ctx = egui::Context::default();
        Theme::built_in().install(&ctx);
        ctx.set_theme(egui::Theme::Dark);
        if let Ok(fonts) = crate::ui::fonts::load().join() {
            ctx.set_fonts(fonts);
        }
        Screen {
            ctx,
            size: Vec2::new(size.0, size.1),
            textures: BTreeMap::new(),
            time: 0.0,
        }
    }

    pub fn frame(&mut self, events: Vec<egui::Event>, mut ui: impl FnMut(&mut Ui)) -> Shown {
        self.time += 0.2;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        self.ctx.set_pixels_per_point(2.0);
        let mut out = self.ctx.run_ui(raw, |u| ui(u));
        for (id, delta) in out
            .textures_delta
            .set
            .iter()
            .flat_map(|(id, all)| all.iter().map(move |d| (id, d)))
        {
            let egui::ImageData::Color(image) = &delta.image;
            let Some([x, y]) = delta.pos else {
                self.textures.insert(*id, (**image).clone());
                continue;
            };
            if let Some(t) = self.textures.get_mut(id) {
                for row in 0..image.size[1] {
                    for col in 0..image.size[0] {
                        t[(x + col, y + row)] = image[(col, row)];
                    }
                }
            }
        }
        out.textures_delta.clear();
        Shown {
            size: self.size,
            shapes: out.shapes,
        }
    }

    /// Enough frames for sizes that settle over a few (dialogs, scroll bars, tables).
    pub fn settle(&mut self, mut ui: impl FnMut(&mut Ui)) -> Shown {
        for _ in 0..4 {
            self.frame(Vec::new(), &mut ui);
        }
        self.frame(Vec::new(), &mut ui)
    }

    /// Clicks the middle of `text`, which `shown` drew.
    pub fn click(&mut self, shown: &Shown, text: &str, mut ui: impl FnMut(&mut Ui)) -> Shown {
        let at = shown.find(text).at.center();
        self.frame(vec![egui::Event::PointerMoved(at)], &mut ui);
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![button], &mut ui);
        }
        self.settle(ui)
    }

    /// Scrolls what's in the middle of the window down as far as it goes.
    pub fn scroll_down(&mut self, mut ui: impl FnMut(&mut Ui)) -> Shown {
        let middle = (self.size / 2.0).to_pos2();
        self.frame(vec![egui::Event::PointerMoved(middle)], &mut ui);
        for _ in 0..20 {
            let wheel = egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -400.0),
                phase: egui::TouchPhase::Move,
                modifiers: Default::default(),
            };
            self.frame(vec![wheel], &mut ui);
        }
        self.settle(ui)
    }

    /// Saves a picture of what's shown, when `LAUNCHER_SHOTS` says where.
    pub fn save(&self, shown: &Shown, name: &str) {
        let Some(dir) = std::env::var_os("LAUNCHER_SHOTS").map(PathBuf::from) else {
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        let k = 2.0;
        let (w, h) = ((self.size.x * k) as usize, (self.size.y * k) as usize);
        let bg = self.ctx.style_of(egui::Theme::Dark).visuals.panel_fill;
        let mut px = vec![[bg.r() as f32, bg.g() as f32, bg.b() as f32]; w * h];
        for p in self.ctx.tessellate(shown.shapes.clone(), k) {
            let egui::epaint::Primitive::Mesh(mesh) = p.primitive else {
                continue;
            };
            let Some(tex) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let clip = (p.clip_rect * k).intersect(Rect::from_min_size(Pos2::ZERO, self.size * k));
            for t in mesh.indices.as_chunks::<3>().0 {
                let v = [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]);
                let q = v.map(|v| v.pos * k);
                let area = (q[1] - q[0]).x * (q[2] - q[0]).y - (q[1] - q[0]).y * (q[2] - q[0]).x;
                if area.abs() < 1e-6 {
                    continue;
                }
                let b = Rect::from_points(&q).intersect(clip);
                for y in
                    b.top().floor().max(0.0) as usize..(b.bottom().ceil().max(0.0) as usize).min(h)
                {
                    for x in b.left().floor().max(0.0) as usize
                        ..(b.right().ceil().max(0.0) as usize).min(w)
                    {
                        let at = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                        if !clip.contains(at) {
                            continue;
                        }
                        let edge = |a: Pos2, b: Pos2| {
                            ((b - a).x * (at - a).y - (b - a).y * (at - a).x) / area
                        };
                        let w0 = edge(q[1], q[2]);
                        let w1 = edge(q[2], q[0]);
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        let mix = |f: &dyn Fn(&egui::epaint::Vertex) -> f32| {
                            f(&v[0]) * w0 + f(&v[1]) * w1 + f(&v[2]) * w2
                        };
                        let u = (mix(&|v| v.uv.x) * tex.size[0] as f32) as usize;
                        let s = (mix(&|v| v.uv.y) * tex.size[1] as f32) as usize;
                        let c = tex[(u.min(tex.size[0] - 1), s.min(tex.size[1] - 1))];
                        let a = mix(&|v| v.color.a() as f32) * c.a() as f32 / 255.0;
                        let d = &mut px[y * w + x];
                        for (i, d) in d.iter_mut().enumerate() {
                            let s = mix(&|v| v.color[i] as f32) * c[i] as f32 / 255.0;
                            *d = s + *d * (1.0 - a / 255.0);
                        }
                    }
                }
            }
        }
        let bytes: Vec<u8> = px
            .iter()
            .flat_map(|p| p.map(|c| c.clamp(0.0, 255.0) as u8))
            .collect();
        let f = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&bytes).unwrap();
    }
}

impl Shown {
    fn words(&self) -> Vec<Word> {
        fn walk(s: &egui::Shape, clip: Rect, out: &mut Vec<Word>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
                egui::Shape::Text(t) => {
                    let (text, at) = (t.galley.text(), t.visual_bounding_rect());
                    if !text.trim().is_empty() && at.is_positive() {
                        let text = text.to_string();
                        out.push(Word { text, at, clip });
                    }
                }
                _ => {}
            }
        }
        let window = Rect::from_min_size(Pos2::ZERO, self.size);
        let mut out = Vec::new();
        for s in &self.shapes {
            walk(&s.shape, s.clip_rect.intersect(window), &mut out);
        }
        out
    }

    fn find(&self, text: &str) -> Word {
        let mut words = self.words();
        match words.iter().rposition(|w| w.text == text) {
            Some(i) => words.swap_remove(i),
            None => panic!("{:?}: no \u{201c}{text}\u{201d} in {words:#?}", self.size),
        }
    }

    /// `text` is all in view.
    pub fn whole(&self, text: &str) {
        let w = self.find(text);
        assert!(
            w.clip.expand(1.0).contains_rect(w.at),
            "{:?}: {w:?} isn't all in view",
            self.size
        );
    }

    /// No text goes past the side of what it's in, where scrolling down can't show it. Text in
    /// fields does (`fields`, how each starts).
    pub fn nothing_cut(&self, fields: &[&str]) {
        let cut: Vec<_> = self
            .words()
            .into_iter()
            .filter(|w| w.at.left() < w.clip.left() - 1.0 || w.at.right() > w.clip.right() + 1.0)
            .filter(|w| !fields.iter().any(|f| w.text.starts_with(f)))
            .collect();
        assert!(cut.is_empty(), "{:?}: cut off: {cut:#?}", self.size);
    }

    /// No text is drawn over other text.
    pub fn apart(&self) {
        let words = self.words();
        for (i, a) in words.iter().enumerate() {
            for b in &words[i + 1..] {
                let both = a.at.intersect(a.clip).intersect(b.at).intersect(b.clip);
                let over = both.width() > 2.0 && both.height() > 2.0;
                assert!(!over, "{:?}: {a:?} is over {b:?}", self.size);
            }
        }
    }
}

/// The window's panel, as `App::ui` has it.
pub(crate) fn window(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::central_panel(ui.style())
                .inner_margin(egui::Margin::same(theme::extras(ui).margin as i8)),
        )
        .show(ui, add);
}

const LONG_DIR: &str = "/Users/someone/Library/CloudStorage/Company Shared Drive/Projects/2026/Environment Art/Outdoor Vegetation Kit/Source Assets/tools-and-pipelines";

fn long_recent() -> Vec<PathBuf> {
    let dir = std::env::temp_dir().join(format!("launcher-ui-recent-{}", std::process::id()));
    let deep = dir.join("Projects with a long name/2026/Environment Art/Outdoor Vegetation Kit/Source Assets/tools-and-pipelines/builds");
    std::fs::create_dir_all(&deep).unwrap();
    let a = deep.join("Audit every model in the outdoor vegetation kit and optimize the ones that need it.launcher");
    let b = deep.join("Get latest.launcher");
    for f in [&a, &b] {
        std::fs::write(f, "").unwrap();
    }
    let gone = Path::new(LONG_DIR).join("Gone.launcher");
    let nospace = Path::new("/Volumes")
        .join("x".repeat(160))
        .join("NoSpaces.launcher");
    vec![a, b, gone, nospace]
}

const LONG_BRANCH: &str =
    "feature/a-very-long-branch-name-that-someone-made-from-a-ticket-title-1234";

pub(crate) const TOOL: &str = r#"
tool "Audit and optimize the outdoor vegetation kit" format=2 requires="0.2"
window {
    info "Audit every FBX and glTF model in a folder with an audit preset, then run an Opt preset on just the models that need fixing. It writes the results beside the models."
    file "rules" label="Audit preset" extensions="json"
    folder "models" label="Models folder"
    choice "branch" label="Branch" {
        option "feature/a-very-long-branch-name-that-someone-made-from-a-ticket-title-1234"
        option "main"
    }
    choice "mode" label="Start in" show-as="buttons" {
        option "Game"
        option "Pattern sandbox"
        option "Robot sandbox"
        option "Benchmark"
    }
    tick-box "all" label="Also look in the folders inside it, and in the folders inside those"
    row {
        text "from" label="From"
        text "to" label="To"
        number "n" label="How many"
    }
    section "Where the results go" {
        folder "out" label="Save to"
        text "name" label="Name"
    }
    pages {
        page "General settings" { text "p1" label="One"; }
        page "Compression and textures" { text "p2" label="Two"; }
        page "Levels of detail" { text "p3" label="Three"; }
    }
    button "start" label="Audit and optimize"
    button "other" label="Audit the models, then open the folder with the results in it"
}
steps "start" {
    review3d.audit "audit" profile="{rules}" models="{models}"
    review3d.run-preset "optimize" preset="{rules}" models="{audit.to-fix}" save-to="{out}" label="Optimize only the models that the audit said need fixing"
    files.show-in-folder "show" path="{out}"
}
steps "other" {
    review3d.audit "audit2" profile="{rules}" models="{models}"
}
"#;

/// [`TOOL`] without its row of three fields, which needs a wider window than the smallest (a
/// form that does scrolls sideways).
pub(crate) fn narrow_tool() -> String {
    let (start, end) = (
        TOOL.find("    row {").unwrap(),
        TOOL.find("    section ").unwrap(),
    );
    format!("{}{}", &TOOL[..start], &TOOL[end..])
}

pub(crate) fn tool_file(name: &str, text: &str) -> PathBuf {
    let dir = use_test_data_dir().join("tools");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{name}.launcher"));
    std::fs::write(&p, text).unwrap();
    p
}

#[test]
fn home() {
    let recent = long_recent();
    let problem = "Couldn't write /Users/someone/a long path/that goes on/file.launcher: \
                   permission denied (os error 13)";
    for size in SIZES {
        let mut s = Screen::new(size);
        let shown = s.settle(|ui| {
            window(ui, |ui| {
                crate::ui::home::show(ui, &recent, Some(problem));
            })
        });
        s.save(&shown, &format!("home-{}x{}", size.0, size.1));
        shown.nothing_cut(&[]);
        shown.apart();
    }
}

#[test]
fn new_tool() {
    for size in SIZES {
        let mut s = Screen::new(size);
        let mut w = crate::ui::home::Wizard::new();
        w.folder = LONG_DIR.to_string();
        let shown = s.settle(|ui| {
            window(ui, |ui| {
                crate::ui::home::wizard(ui, &mut w);
            })
        });
        s.save(&shown, &format!("new-tool-{}x{}", size.0, size.1));
        shown.whole("Next: choose where to save it");
        shown.whole("Cancel");
        shown.nothing_cut(&[LONG_DIR]);
        shown.apart();
    }
}

#[test]
fn tool_window() {
    let (wide, narrow) = (tool_file("form", TOOL), tool_file("narrow", &narrow_tool()));
    for size in SIZES {
        let mut s = Screen::new(size);
        let mut d = crate::ui::document::Document::open(
            if size.0 < 480.0 { &narrow } else { &wide }.clone(),
            Vec::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            None,
        );
        let mut draw = |ui: &mut Ui| window(ui, |ui| d.ui(ui));
        let shown = s.settle(&mut draw);
        s.save(&shown, &format!("tool-{}x{}", size.0, size.1));
        shown.nothing_cut(&[]);
        shown.apart();
        // The last button can be scrolled to.
        let shown = s.scroll_down(&mut draw);
        s.save(&shown, &format!("tool-{}x{}-end", size.0, size.1));
        shown.whole("Audit the models, then open the folder with the results in it");
    }
}

/// A drop-down's menu with a choice longer than the window is wide.
#[test]
fn long_choices() {
    let p = tool_file("choices", TOOL);
    let mut s = Screen::new((320.0, 480.0));
    let mut d =
        crate::ui::document::Document::open(p, Vec::new(), BTreeMap::new(), BTreeMap::new(), None);
    let mut draw = |ui: &mut Ui| window(ui, |ui| d.ui(ui));
    let shown = s.settle(&mut draw);
    let shown = s.click(&shown, LONG_BRANCH, &mut draw);
    s.save(&shown, "choices");
    shown.whole("main");
    shown.whole(LONG_BRANCH);
}
