use std::f32::consts::PI;
use std::sync::LazyLock;

use rune::{Cursor, CursorImage};

// The size of the system's own cursors, drawn for a 200% display; Rune scales it for the others.
const SIDE_IN_POINTS: f32 = 24.0;
const PIXELS_PER_POINT: f32 = 2.0;
const SIDE: u32 = (SIDE_IN_POINTS * PIXELS_PER_POINT) as u32;

// A quarter turn's worth of circle, whose middle lies low enough to centre the arrow on the canvas.
const CIRCLE_MIDDLE: [f32; 2] = [12.0, 19.0];
const RADIUS: f32 = 10.0;
const FIRST_END: f32 = -140.0 / 180.0 * PI;
const LAST_END: f32 = -40.0 / 180.0 * PI;
const HALF_STROKE: f32 = 1.2;
const HEAD_LENGTH: f32 = 4.5;
const HEAD_HALF_WIDTH: f32 = 3.5;
const DARK_EDGE: f32 = 1.3;

const FACINGS: usize = 8;
const FACING_STEP: f32 = 2.0 * PI / FACINGS as f32;

// A light arrow with a dark edge, to show on any picture. It bends round what lies on the other
// side of it: `across` and `down` say which side or corner of the frame the pointer is at.
pub(super) fn turn_cursor(across: i8, down: i8) -> Cursor {
    static IMAGES: LazyLock<[CursorImage; FACINGS]> = LazyLock::new(|| {
        std::array::from_fn(|facing| {
            let middle = [SIDE / 2; 2];
            let pixels = pixels(facing as f32 * FACING_STEP);
            CursorImage::rgba(SIDE, SIDE, &pixels, middle, PIXELS_PER_POINT)
                .expect("the cursor's constant size is within Rune's limits")
        })
    });
    let clockwise_from_the_top = f32::from(across).atan2(-f32::from(down));
    let facing = (clockwise_from_the_top / FACING_STEP).round() as i32;
    Cursor::Image(IMAGES[facing.rem_euclid(FACINGS as i32) as usize])
}

fn pixels(clockwise: f32) -> Vec<u8> {
    let (sin, cos) = clockwise.sin_cos();
    let from_middle = |index: u32| (index as f32 + 0.5) / PIXELS_PER_POINT - SIDE_IN_POINTS / 2.0;
    let turned_back = |[x, y]: [f32; 2]| {
        [x * cos + y * sin, y * cos - x * sin].map(|offset| offset + SIDE_IN_POINTS / 2.0)
    };
    let covered = |distance: f32| (0.5 - distance * PIXELS_PER_POINT).clamp(0.0, 1.0);
    (0..SIDE)
        .flat_map(|row| (0..SIDE).map(move |column| [from_middle(column), from_middle(row)]))
        .flat_map(|point| {
            let distance = distance_to_the_arrow(turned_back(point));
            let (light, opaque) = (covered(distance), covered(distance - DARK_EDGE));
            let shade = match opaque > 0.0 {
                true => (light / opaque * 255.0).round() as u8,
                false => 0,
            };
            [shade, shade, shade, (opaque * 255.0).round() as u8]
        })
        .collect()
}

// Negative inside the arrow.
fn distance_to_the_arrow(point: [f32; 2]) -> f32 {
    [(FIRST_END, -1.0), (LAST_END, 1.0)]
        .into_iter()
        .map(|(end, onwards)| distance_to_triangle(point, head_at(end, onwards)))
        .fold(distance_to_the_arc(point) - HALF_STROKE, f32::min)
}

fn distance_to_the_arc([x, y]: [f32; 2]) -> f32 {
    let [across, down] = [x - CIRCLE_MIDDLE[0], y - CIRCLE_MIDDLE[1]];
    if (FIRST_END..=LAST_END).contains(&down.atan2(across)) {
        return (across.hypot(down) - RADIUS).abs();
    }
    let to_end = |end: f32| (across - RADIUS * end.cos()).hypot(down - RADIUS * end.sin());
    to_end(FIRST_END).min(to_end(LAST_END))
}

fn head_at(end: f32, onwards: f32) -> [[f32; 2]; 3] {
    let (sin, cos) = end.sin_cos();
    let base = [
        CIRCLE_MIDDLE[0] + RADIUS * cos,
        CIRCLE_MIDDLE[1] + RADIUS * sin,
    ];
    let tip = [
        base[0] - onwards * sin * HEAD_LENGTH,
        base[1] + onwards * cos * HEAD_LENGTH,
    ];
    let corner = |side: f32| {
        [
            base[0] + side * cos * HEAD_HALF_WIDTH,
            base[1] + side * sin * HEAD_HALF_WIDTH,
        ]
    };
    [tip, corner(1.0), corner(-1.0)]
}

// Negative inside the triangle.
fn distance_to_triangle([x, y]: [f32; 2], corners: [[f32; 2]; 3]) -> f32 {
    let edges = [0, 1, 2].map(|first| (corners[first], corners[(first + 1) % 3]));
    let distance = edges
        .iter()
        .map(|&([from_x, from_y], [to_x, to_y])| {
            let [along_x, along_y] = [to_x - from_x, to_y - from_y];
            let share = (((x - from_x) * along_x + (y - from_y) * along_y)
                / (along_x * along_x + along_y * along_y))
                .clamp(0.0, 1.0);
            (x - from_x - share * along_x).hypot(y - from_y - share * along_y)
        })
        .fold(f32::INFINITY, f32::min);
    let sides = edges.map(|([from_x, from_y], [to_x, to_y])| {
        (to_x - from_x) * (y - from_y) - (to_y - from_y) * (x - from_x) > 0.0
    });
    match sides[0] == sides[1] && sides[1] == sides[2] {
        true => -distance,
        false => distance,
    }
}
