//! How long the GPU takes for each kind of shape, over a screen as large as that of a telephone.
//! Runs without a window, so on Android it can be started with `adb shell`.
use rust_glass::headless::Headless;
use rust_glass::paint::Liquid;
use rust_glass::prelude::*;

struct Scene(&'static str, usize, f32);
impl App for Scene {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let all = ctx.screen;
        let Scene(kind, count, t) = *self;
        let n = count as f32;
        region(ctx, "weigh", all, |ui| {
            let mut p = ui.painter();
            for i in 0..count {
                let k = 0.1 + 0.5 * i as f32 / n + 0.05 * t.sin();
                let c = Color::rgba(k, 0.3, 0.5, 0.5);
                match kind {
                    "plain" => p.fill(all, 0.0, c),
                    "gradient" => p.gradient(all, 0.0, c, Color::rgba(0.1, 0.1, 0.1, 0.5), vec2(0.0, 1.0)),
                    "slanted" => p.gradient(all, 0.0, c, Color::rgba(0.1, 0.1, 0.1, 0.5), vec2(0.3, 1.0)),
                    "rounded" => p.fill(all, 20.0, c),
                    "shadow" => p.shadow(all.shrink(20.0), 20.0, 20.0, c),
                    "masked" => {
                        let m = p.add_mask(all, 20.0, false, Default::default());
                        p.with_mask(m, |p| p.fill(all, 20.0, c))
                    }
                    "liquid" => p.liquid(all, &Liquid { colors: [c.alpha(1.0); 4], time: t, beat: 0.0, open: 0.0, spread: 1.0, corner: 0, push: Vec2::ZERO, pushed: 0., ripple: Vec2::ZERO, rippled: 1., tilt: Vec2::ZERO }),
                    _ => (),
                }
            }
            drop(p);
            if kind == "text" {
                let l = ui.layout_text(&"The quick brown fox jumps over the lazy dog. ".repeat(4), &TextStyle::new(16.0).wrap(all.width()));
                for i in 0..count {
                    ui.painter().text(vec2(0.0, (i as f32 * l.size.y + t).rem_euclid(all.height())), &l, Color::WHITE)
                }
            }
        })
    }
}

fn main() {
    let mut host = Headless::new(1080, 2400, 2.4).unwrap();
    host.set_full_redraw(true);
    println!("{}", host.describe());
    for (kind, count) in [
        ("nothing", 0), ("plain", 1), ("plain", 5), ("gradient", 5), ("slanted", 1), ("slanted", 5), ("rounded", 1), ("rounded", 5),
        ("masked", 5), ("shadow", 1), ("shadow", 5), ("liquid", 1), ("text", 10), ("text", 30),
    ] {
        let mut scene = Scene(kind, count, 0.0);
        let (mut wall, mut gpu) = (Vec::new(), Vec::new());
        for i in 0..30 {
            scene.2 = i as f32 * 0.1;
            let at = std::time::Instant::now();
            host.step(&mut scene, 1.0 / 60.0, &[]);
            if i >= 10 {
                wall.push(at.elapsed().as_secs_f32() * 1000.0);
                gpu.extend(host.info.gpu.gpu_ms_last)
            }
        }
        for v in [&mut wall, &mut gpu] {
            v.sort_by(f32::total_cmp)
        }
        let mid = |v: &[f32]| v.get(v.len() / 2).copied().unwrap_or(-1.0);
        println!("{kind:9} x{count:<3} {:6.1} ms, GPU {:6.1} ms", mid(&wall), mid(&gpu));
    }
}
