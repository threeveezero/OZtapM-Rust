//! One bounded background worker. Rejections produce no UI or console alerts.
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use crate::library::{self, Library};

pub enum Imported {
    Map { folder: PathBuf, library: Library },
    Skin(PathBuf),
}

pub struct ContentImporter {
    requests: SyncSender<PathBuf>,
    results: Receiver<Option<Imported>>,
    outstanding: usize,
}

impl Default for ContentImporter {
    fn default() -> Self {
        Self::with_handler(|path| {
            let skin = path.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("osk"));
            if skin {
                crate::skin_store::import_osk(&path).ok().map(Imported::Skin)
            } else {
                library::import_map_file(&path).ok().map(|folder| Imported::Map { folder, library: Library::load_all() })
            }
        })
    }
}

impl ContentImporter {
    fn with_handler(handler: impl Fn(PathBuf) -> Option<Imported> + Send + 'static) -> Self {
        let (requests, incoming) = mpsc::sync_channel::<PathBuf>(4);
        let (finished, results) = mpsc::sync_channel(4);
        std::thread::Builder::new().name("content-safety".into()).spawn(move || {
            while let Ok(path) = incoming.recv() {
                let result = handler(path);
                if finished.send(result).is_err() { break; }
            }
        }).ok(); // Failure leaves a disconnected queue; fail closed.
        Self { requests, results, outstanding: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn checks_run_off_thread_and_queue_is_bounded() {
        let main_thread = std::thread::current().id();
        let (allow, gate) = mpsc::channel();
        let (observed, received) = mpsc::channel();
        let gate = std::sync::Mutex::new(gate);
        let mut importer = ContentImporter::with_handler(move |path| {
            assert_ne!(std::thread::current().id(), main_thread);
            gate.lock().unwrap().recv().unwrap();
            observed.send(path.clone()).unwrap();
            Some(Imported::Skin(path))
        });
        for i in 0..20 { importer.submit(PathBuf::from(i.to_string())); }
        assert_eq!(importer.outstanding, 4);
        for _ in 0..4 { allow.send(()).unwrap(); }
        for _ in 0..4 { received.recv_timeout(Duration::from_secs(5)).unwrap(); }
        for _ in 0..4 { assert!(importer.results.recv_timeout(Duration::from_secs(5)).unwrap().is_some()); }
        assert!(received.try_recv().is_err());
    }
    #[test]
    fn rejected_import_has_no_success_event_and_worker_keeps_running() {
        let mut importer = ContentImporter::with_handler(|path| {
            if path == PathBuf::from("bad") { None } else { Some(Imported::Skin(path)) }
        });
        importer.submit(PathBuf::from("bad"));
        importer.submit(PathBuf::from("good"));
        assert!(importer.results.recv_timeout(Duration::from_secs(5)).unwrap().is_none());
        match importer.results.recv_timeout(Duration::from_secs(5)).unwrap() {
            Some(Imported::Skin(path)) => assert_eq!(path, PathBuf::from("good")),
            _ => panic!("expected only valid import"),
        }
    }
}

impl ContentImporter {
    pub fn submit(&mut self, path: PathBuf) {
        if self.outstanding < 4 && self.requests.try_send(path).is_ok() { self.outstanding += 1; }
    }

    pub fn poll(&mut self) -> Option<Imported> {
        while let Ok(result) = self.results.try_recv() {
            self.outstanding = self.outstanding.saturating_sub(1);
            if result.is_some() { return result; }
        }
        None
    }
}
