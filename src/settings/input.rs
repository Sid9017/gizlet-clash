use super::{
    ray::Ray,
    ui::{Key, Ui},
    view,
};

const KEYS: [Key; 10] = [
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Ok,
    Key::Back,
    Key::X,
    Key::Prev,
    Key::Next,
    Key::Done,
];

pub fn keyboard(swap: bool) -> [&'static [i32]; 10] {
    // GLFW/raylib key codes. A/B/X/Y mirror the prototype, K/J/I/U are
    // Gizlet's default desktop shortcuts. Q/E and P are L1/R1 and Start.
    [
        &[265],
        &[264],
        &[263],
        &[262],
        if swap {
            &[257, 32, 75, 66]
        } else {
            &[257, 32, 75, 65]
        },
        if swap {
            &[256, 259, 74, 65]
        } else {
            &[256, 259, 74, 66]
        },
        &[88, 73],
        &[81, 91],
        &[69, 93],
        &[80, 335],
    ]
}

#[derive(Default)]
pub struct Input {
    #[cfg(target_os = "linux")]
    device: gizlet_device_input::Input,
    previous: [bool; 10],
    repeat_at: [u64; 4],
    focused: bool,
    last: u64,
    drag: Option<f32>,
}

impl Input {
    pub fn update(&mut self, r: &Ray, u: &mut Ui, now: u64) -> bool {
        // Enter/Escape remain keyboard confirm/back. The letter keys mirror
        // the physical face buttons, including a swapped A and B.
        let keys = keyboard(u.swapped);
        let down = keys.map(|codes| codes.iter().any(|&k| r.down(k)));
        let tap = keys.map(|codes| codes.iter().any(|&k| r.pressed(k)));
        let y = r.down(89) || r.down(85);
        #[cfg(target_os = "linux")]
        let (down, tap, y) = {
            let (mut down, mut tap) = (down, tap);
            // Input::default uses InputConfig::load, including GIZLET_SWAP_AB.
            // A second swap here would undo the launcher's choice.
            use gizlet_device_input::Button::*;
            let frame = self.device.read(now as f64 / 1000.);
            for (i, key) in [Up, Down, Left, Right, A, B, X, L1, R1, Start]
                .into_iter()
                .enumerate()
            {
                down[i] |= frame.mapped.down(key);
                tap[i] |= frame.presses[key as usize];
            }
            (down, tap, y || frame.mapped.down(Y))
        };
        let focused = r.focused();
        let accepting = focused && self.focused && now.saturating_sub(self.last) < 500;
        self.focused = focused;
        self.last = now;
        let mut event = None;
        for (i, key) in KEYS.into_iter().enumerate() {
            let mut hit = tap[i] || (down[i] && !self.previous[i]);
            if i < 4 {
                if !accepting || hit || !down[i] {
                    self.repeat_at[i] = now + 380;
                } else if now >= self.repeat_at[i] {
                    hit = true;
                    self.repeat_at[i] = now + 110;
                }
            }
            if hit && accepting {
                event = Some(key);
            }
        }
        self.previous = down;
        let (x, my, pressed, held, wheel) = r.mouse();
        if !held || !accepting {
            self.drag = None;
        }
        if accepting {
            if let Some((top, h, track, travel)) = view::rail(r, u) {
                if pressed && x > r.w - 40. && my >= track && my <= track + travel + h {
                    self.drag = Some(if (top..top + h).contains(&my) {
                        my - top
                    } else {
                        h * 0.5
                    });
                }
                if let Some(offset) = self.drag {
                    u.scroll((my - track - offset) / travel, now);
                }
            } else {
                self.drag = None;
            }
            if wheel.abs() > 0.1 && u.editor.is_none() {
                event = Some(if wheel > 0. { Key::Up } else { Key::Down });
            }
            if let Some(key) = event {
                u.key(key, now);
            }
        }
        u.power(y, accepting && event.is_none(), now);
        self.drag.is_some()
    }
}
