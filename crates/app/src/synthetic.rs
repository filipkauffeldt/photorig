use photorig_preview::RgbaImage;

type Rgb = [f32; 3];

const SHRINK_IN_TESTS: u32 = if cfg!(test) { 4 } else { 1 };
pub(crate) const PREVIEW_EDGES: (u32, u32) = (1620 / SHRINK_IN_TESTS, 1080 / SHRINK_IN_TESTS);
pub(crate) const FULL_EDGES: (u32, u32) = (6048 / SHRINK_IN_TESTS, 4024 / SHRINK_IN_TESTS);

const SKIES: [(Rgb, Rgb); 5] = [
    ([92.0, 120.0, 156.0], [196.0, 204.0, 210.0]),
    ([70.0, 82.0, 122.0], [222.0, 168.0, 132.0]),
    ([120.0, 136.0, 148.0], [200.0, 200.0, 196.0]),
    ([38.0, 52.0, 82.0], [128.0, 130.0, 156.0]),
    ([104.0, 150.0, 172.0], [224.0, 214.0, 188.0]),
];
const LANDS: [Rgb; 4] = [
    [82.0, 96.0, 70.0],
    [112.0, 94.0, 70.0],
    [66.0, 84.0, 92.0],
    [90.0, 78.0, 88.0],
];
const SUN: Rgb = [244.0, 232.0, 208.0];
const SHADOW: Rgb = [16.0, 18.0, 20.0];

struct Scene {
    sky_top: Rgb,
    sky_horizon: Rgb,
    far_land: Rgb,
    near_land: Rgb,
    far_ridge: Vec<u32>,
    near_ridge: Vec<u32>,
    sun_center: [f32; 2],
    sun_radius: f32,
}

pub(crate) fn full_picture_size(index: u32) -> (u32, u32) {
    let (long_edge, short_edge) = FULL_EDGES;
    standing(index, long_edge, short_edge)
}

fn standing(index: u32, long_edge: u32, short_edge: u32) -> (u32, u32) {
    let upright = index % 7 == 3;
    match upright {
        true => (short_edge, long_edge),
        false => (long_edge, short_edge),
    }
}

pub(crate) fn landscape(index: u32, long_edge: u32, short_edge: u32) -> RgbaImage {
    let (width, height) = standing(index, long_edge, short_edge);
    let scene = compose_scene(index, width, height, short_edge);
    paint(&scene, width, height)
}

fn compose_scene(index: u32, width: u32, height: u32, short_edge: u32) -> Scene {
    let random = |salt: u32| pseudo_random(index, salt);
    let (sky_top, sky_horizon) = SKIES[(random(1) * 4.99) as usize];
    let land = LANDS[(random(2) * 3.99) as usize];
    let ridge = |base: f32, swing: f32, salt: u32| {
        ridge_line(
            width,
            height,
            base,
            swing,
            random(salt) * 6.3,
            3.0 + random(salt + 1) * 5.0,
        )
    };
    Scene {
        sky_top,
        sky_horizon,
        far_land: mix(land, sky_horizon, 0.45),
        near_land: mix(land, [20.0, 22.0, 24.0], 0.45),
        far_ridge: ridge(0.58 + random(3) * 0.1, 0.07, 4),
        near_ridge: ridge(0.76 + random(6) * 0.08, 0.05, 7),
        sun_center: [
            (0.15 + random(9) * 0.7) * width as f32,
            (0.2 + random(10) * 0.28) * height as f32,
        ],
        sun_radius: short_edge as f32 * 0.075,
    }
}

fn pseudo_random(index: u32, salt: u32) -> f32 {
    let seed = index
        .wrapping_mul(2_654_435_761)
        .wrapping_add(salt.wrapping_mul(40_503));
    ((seed ^ (seed >> 15)).wrapping_mul(2_246_822_519) >> 24) as f32 / 255.0
}

fn ridge_line(width: u32, height: u32, base: f32, swing: f32, phase: f32, waves: f32) -> Vec<u32> {
    (0..width)
        .map(|x| {
            let across = x as f32 / width as f32;
            let y = base
                + swing * (across * waves + phase).sin()
                + swing * 0.4 * (across * waves * 2.7 + phase).sin();
            (y * height as f32) as u32
        })
        .collect()
}

fn paint(scene: &Scene, width: u32, height: u32) -> RgbaImage {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let down = y as f32 / height as f32;
        let sky = mix(scene.sky_top, scene.sky_horizon, (down / 0.68).min(1.0));
        let darkness = (down - 0.55).max(0.0);
        let far = mix(scene.far_land, SHADOW, darkness);
        let near = mix(scene.near_land, SHADOW, darkness);
        let below_sun = y as f32 - scene.sun_center[1];
        for x in 0..width {
            let column = x as usize;
            let color = if y >= scene.near_ridge[column] {
                near
            } else if y >= scene.far_ridge[column] {
                far
            } else {
                let beside_sun = x as f32 - scene.sun_center[0];
                let in_sun = beside_sun.abs() < scene.sun_radius
                    && beside_sun * beside_sun + below_sun * below_sun
                        < scene.sun_radius * scene.sun_radius;
                if in_sun { SUN } else { sky }
            };
            pixels.extend_from_slice(&[color[0] as u8, color[1] as u8, color[2] as u8, 255]);
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

fn mix(from: Rgb, to: Rgb, amount: f32) -> Rgb {
    std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * amount)
}
