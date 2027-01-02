//! Idle menu screensaver: the menu fades away and the logo bounces around.

use std::time::{Duration, Instant};

pub const LOGO_HEIGHT: f32 = 140.0;
const COLOURS: [[f32; 4]; 7] = [
    [1.0, 1.0, 1.0, 1.0],
    [1.0, 0.25, 0.35, 1.0],
    [1.0, 0.65, 0.1, 1.0],
    [0.3, 1.0, 0.4, 1.0],
    [0.2, 0.85, 1.0, 1.0],
    [0.4, 0.45, 1.0, 1.0],
    [1.0, 0.35, 0.95, 1.0],
];

fn clock_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos() as u64 / 100)
}

/// A random wait between one and five minutes.
pub fn random_delay() -> Duration {
    Duration::from_secs(60 + clock_seed() % 241)
}

pub struct Screensaver {
    pub started: Instant,
    last: Instant,
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    colour: usize,
}

impl Screensaver {
    /// Starts where the main menu draws its logo.
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            started: Instant::now(),
            last: Instant::now(),
            x,
            y,
            vx: 150.0,
            vy: 115.0,
            colour: 0,
        }
    }

    pub fn colour(&self) -> [f32; 4] {
        COLOURS[self.colour]
    }

    /// Menu opacity: fades out over the first second.
    pub fn menu_alpha(&self) -> f32 {
        (1.0 - self.started.elapsed().as_secs_f32()).clamp(0.0, 1.0)
    }

    pub fn update(&mut self, max_x: f32, max_y: f32) {
        let step = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        self.advance(step, max_x, max_y);
    }

    fn advance(&mut self, step: f32, max_x: f32, max_y: f32) {
        self.x += self.vx * step;
        self.y += self.vy * step;
        let mut bounced = false;
        if self.x <= 0.0 || self.x >= max_x {
            self.x = self.x.clamp(0.0, max_x);
            self.vx = if self.x <= 0.0 { self.vx.abs() } else { -self.vx.abs() };
            bounced = true;
        }
        if self.y <= 0.0 || self.y >= max_y {
            self.y = self.y.clamp(0.0, max_y);
            self.vy = if self.y <= 0.0 { self.vy.abs() } else { -self.vy.abs() };
            bounced = true;
        }
        if bounced {
            self.colour = (self.colour + 1) % COLOURS.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_is_between_one_and_five_minutes() {
        assert!((60..=300).contains(&random_delay().as_secs()));
    }

    #[test]
    fn logo_stays_inside_and_changes_colour_on_bounce() {
        let mut saver = Screensaver::new(10.0, 10.0);
        let first = saver.colour();
        let mut changed = false;
        for _ in 0..2000 {
            saver.advance(0.05, 1000.0, 600.0);
            assert!((0.0..=1000.0).contains(&saver.x) && (0.0..=600.0).contains(&saver.y));
            changed |= saver.colour() != first;
        }
        assert!(changed);
    }
}
