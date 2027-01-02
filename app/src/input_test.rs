//! Measures how long input waits before the game handles it (F3 overlay).

#[cfg(windows)]
mod system {
    #[repr(C)]
    struct FilterKeys {
        size: u32,
        flags: u32,
        wait: u32,
        delay: u32,
        repeat: u32,
        bounce: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetMessageTime() -> i32;
        fn SystemParametersInfoW(action: u32, param: u32, data: *mut FilterKeys, update: u32)
            -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }

    /// Milliseconds since Windows queued the message being handled.
    pub fn queue_delay() -> Option<u32> {
        // SAFETY: neither call takes arguments or touches our memory.
        let (now, queued) = unsafe { (GetTickCount(), GetMessageTime() as u32) };
        Some(now.wrapping_sub(queued))
    }

    /// Whether Windows Filter Keys is on, which holds back key presses.
    pub fn filter_keys_on() -> bool {
        const SPI_GETFILTERKEYS: u32 = 0x0032;
        let size = std::mem::size_of::<FilterKeys>() as u32;
        let mut keys = FilterKeys {
            size,
            flags: 0,
            wait: 0,
            delay: 0,
            repeat: 0,
            bounce: 0,
        };
        // SAFETY: `keys` is a FILTERKEYS structure of the size passed.
        let ok = unsafe { SystemParametersInfoW(SPI_GETFILTERKEYS, size, &mut keys, 0) };
        ok != 0 && keys.flags & 1 != 0
    }
}

#[cfg(not(windows))]
mod system {
    pub fn queue_delay() -> Option<u32> {
        None
    }

    pub fn filter_keys_on() -> bool {
        false
    }
}

pub use system::filter_keys_on;

#[derive(Default)]
pub struct InputTest {
    pub visible: bool,
    last_name: String,
    last_delay: Option<u32>,
    pub worst_delay: u32,
    filter_keys: bool,
}

impl InputTest {
    pub fn toggle(&mut self) {
        self.visible = !self.visible;
        self.worst_delay = 0;
        self.filter_keys = filter_keys_on();
    }

    pub fn record(&mut self, name: String) {
        self.last_name = name;
        self.last_delay = system::queue_delay();
        self.worst_delay = self.worst_delay.max(self.last_delay.unwrap_or(0));
    }

    pub fn lines(&self, fps: f32) -> Vec<String> {
        let delay = self
            .last_delay
            .map_or_else(|| "-".to_owned(), |delay| format!("{delay} ms"));
        let mut lines = vec![
            format!("INPUT TEST (F3)   {fps:.0} FPS"),
            format!("LAST: {}", self.last_name),
            format!("WAITED: {delay}   WORST: {} ms", self.worst_delay),
        ];
        if self.filter_keys {
            lines.push("WINDOWS FILTER KEYS IS ON - TURN IT OFF".to_owned());
        }
        lines
    }
}
