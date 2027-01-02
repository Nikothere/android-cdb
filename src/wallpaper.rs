//! The picture behind the window, if the user has chosen one.
//!
//! A copy of it is kept beside the config, so the original can go. Only this
//! client ever sees it.
//!
//! A GIF is kept as it is and played by a thread of its own. A small one is read
//! once; a large one again and again, a frame at a time, since all of them at
//! once would be hundreds of megabytes.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::picture::{self, Pixels};

/// The least time between two frames that are shown; those in between are
/// passed over. Every one of them has the whole window drawn again.
const MIN_GAP: Duration = Duration::from_millis(33);
/// How often a window nobody can see is looked at again.
const HIDDEN_POLL: Duration = Duration::from_millis(400);
/// How much the frames of a GIF may come to for all of them to be kept.
const KEPT_BYTES: usize = 64 * 1024 * 1024;

pub struct Wallpaper {
    /// The picture, or the first frame of it.
    pub still: Pixels,
    /// The whole file, where there is more than one.
    pub moving: Option<Arc<Vec<u8>>>,
}

/// Without an extension: it is a JPEG, a PNG or a GIF, and is read by what is
/// in it.
fn path() -> PathBuf {
    crate::config::config_dir().join("wallpaper")
}

/// Keeps a picture, given as its file's bytes, as the wallpaper.
pub fn keep(file: &[u8]) -> Result<Wallpaper> {
    let (bytes, wallpaper) = match moving(file.to_vec()) {
        Some(moving) => (file.to_vec(), moving),
        None => {
            let (bytes, still) = picture::prepare_wallpaper(file)?;
            (bytes, Wallpaper { still, moving: None })
        }
    };
    let target = path();
    let failed = || tr!("could not write {}", "не удалось записать {}", "не вдалося записати {}", "nije moguće upisati {}", target.display());
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).with_context(failed)?;
    }
    // Beside it first, so a write cut short does not cost the old one.
    let fresh = target.with_extension("tmp");
    std::fs::write(&fresh, bytes)
        .and_then(|()| std::fs::rename(&fresh, &target))
        .with_context(failed)?;
    Ok(wallpaper)
}

/// The wallpaper from the last run. `None` if there is none.
pub fn load() -> Option<Wallpaper> {
    let bytes = std::fs::read(path()).ok()?;
    let still = picture::decode_wallpaper(&bytes);
    moving(bytes).or(still.map(|still| Wallpaper { still, moving: None }))
}

fn moving(bytes: Vec<u8>) -> Option<Wallpaper> {
    let mut frames = picture::frames(&bytes)?;
    let still = frames.next()?.pixels();
    frames.next()?;
    drop(frames);
    Some(Wallpaper { still, moving: Some(Arc::new(bytes)) })
}

pub fn remove() -> std::io::Result<()> {
    match std::fs::remove_file(path()) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// A wallpaper being played, until this is dropped.
pub struct Playing(Arc<AtomicBool>);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Plays a GIF over and over. `show` is given each frame as its time comes, and
/// whether it is no longer wanted; it says whether anybody can see it, or
/// `None` once there is nobody to show it to.
pub fn play(file: Arc<Vec<u8>>, show: impl Fn(Pixels, Arc<AtomicBool>) -> Option<bool> + Send + 'static) -> Playing {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let thread = std::thread::Builder::new().name("wallpaper".into());
    if let Err(err) = thread.spawn(move || run(&file, &stopped, show)) {
        eprintln!("the wallpaper stands still: {err}");
    }
    Playing(stop)
}

fn run(file: &[u8], stop: &Arc<AtomicBool>, show: impl Fn(Pixels, Arc<AtomicBool>) -> Option<bool>) {
    let mut screen = Screen { stop, show, due: Instant::now(), shown: None };
    let mut kept = Vec::new();
    let mut room = KEPT_BYTES;
    while let Some(frames) = picture::frames(file) {
        let mut any = false;
        for frame in frames {
            any = true;
            let lasts = frame.lasts();
            if room == 0 {
                if !screen.turn(lasts, || frame.pixels()) {
                    return;
                }
                continue;
            }
            let pixels = frame.pixels();
            room = room.saturating_sub(pixels.as_bytes().len());
            if room > 0 {
                kept.push((lasts, pixels.clone()));
            } else {
                kept = Vec::new();
            }
            if !screen.turn(lasts, || pixels) {
                return;
            }
        }
        if !any {
            return;
        }
        if room > 0 {
            break;
        }
    }
    // All of it fits: no need to read it again.
    while !kept.is_empty() {
        for (lasts, pixels) in &kept {
            if !screen.turn(*lasts, || pixels.clone()) {
                return;
            }
        }
    }
}

/// Where the frames go, and when.
struct Screen<'a, Show> {
    stop: &'a Arc<AtomicBool>,
    show: Show,
    /// When the next frame's time comes.
    due: Instant,
    /// When the last one that was shown came, and not to be followed for a
    /// `MIN_GAP`.
    shown: Option<Instant>,
}

impl<Show: Fn(Pixels, Arc<AtomicBool>) -> Option<bool>> Screen<'_, Show> {
    /// Waits for a frame's time and shows it, or passes it over. Says whether to
    /// go on.
    fn turn(&mut self, lasts: Duration, pixels: impl FnOnce() -> Pixels) -> bool {
        let at = self.due;
        self.due += lasts;
        if self.shown.is_some_and(|shown| at < shown + MIN_GAP) {
            return !self.stop.load(Ordering::Relaxed);
        }
        let pixels = pixels();
        if !self.wait(at) {
            return false;
        }
        let held_up = loop {
            let asked = Instant::now();
            match (self.show)(pixels.clone(), self.stop.clone()) {
                None => return false,
                Some(true) => break asked.elapsed(),
                Some(false) if !self.wait(Instant::now() + HIDDEN_POLL) => return false,
                Some(false) => {}
            }
        };
        // Out of sight for a while, or a machine that cannot keep up: go on
        // from here rather than rush through what was missed.
        let mut late = Instant::now().saturating_duration_since(self.due);
        if late < Duration::from_millis(100) {
            late = Duration::ZERO;
        }
        self.due += late;
        // A window that was still busy drawing the last one is given time for
        // everything else it has to do, and frames are missed instead.
        self.shown = Some(at + late + held_up * 2);
        true
    }

    /// Sleeps until then. Says whether the wallpaper is still wanted.
    fn wait(&self, until: Instant) -> bool {
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return false;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            std::thread::sleep(left.min(Duration::from_millis(200)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// What is shown of a GIF in `time`, by the colour of the first pixel.
    fn watch(delays: &[u32], time: Duration, seen: bool) -> Vec<u8> {
        let file = picture::tests::gif(40, 20, delays);
        let out = Arc::new(Mutex::new(Vec::new()));
        let record = out.clone();
        let playing = play(Arc::new(file), move |pixels, _| {
            record.lock().unwrap().push(pixels.as_slice()[0].r);
            Some(seen)
        });
        std::thread::sleep(time);
        drop(playing);
        std::thread::sleep(Duration::from_millis(250));
        let stopped_at = out.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(150));
        let out = out.lock().unwrap().clone();
        assert_eq!(out.len(), stopped_at, "goes on after it was dropped");
        out
    }

    #[test]
    fn a_gif_goes_round_in_its_own_time() {
        let shown = watch(&[100, 100, 100], Duration::from_millis(1000), true);
        assert!((6..=14).contains(&shown.len()), "{shown:?}");
        assert!(shown.windows(2).all(|two| two[0] != two[1]), "{shown:?}");
        assert_eq!(shown[0], shown[3], "{shown:?}");
    }

    #[test]
    fn frames_that_come_too_fast_are_passed_over() {
        let shown = watch(&[20, 20, 20, 20, 20, 20, 20], Duration::from_millis(1000), true);
        assert!(shown.len() <= 32, "{}", shown.len());
        assert!(shown.len() >= 8, "{}", shown.len());
    }

    #[test]
    fn a_gif_too_large_to_keep_goes_round_as_well() {
        let file = picture::tests::gif(1280, 1280, &[10; 12]);
        assert!(1280 * 1280 * 4 * 12 > KEPT_BYTES);
        let out = Arc::new(Mutex::new(Vec::new()));
        let record = out.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        // Without the waiting: what matters is which frames come.
        let playing = play(Arc::new(file), move |pixels, _| {
            let mut out = record.lock().unwrap();
            out.push(pixels.as_slice()[0].r);
            if out.len() == 14 {
                let _ = tx.send(());
            }
            Some(true)
        });
        rx.recv_timeout(Duration::from_secs(40)).expect("a second round");
        drop(playing);
        let out = out.lock().unwrap();
        assert!(out[1..].contains(&out[0]), "{out:?}");
    }

    #[test]
    fn a_window_that_cannot_keep_up_is_shown_less() {
        let busy = Arc::new(Mutex::new(Duration::ZERO));
        let record = busy.clone();
        let playing = play(Arc::new(picture::tests::gif(8, 8, &[40; 8])), move |_, _| {
            std::thread::sleep(Duration::from_millis(60));
            *record.lock().unwrap() += Duration::from_millis(60);
            Some(true)
        });
        std::thread::sleep(Duration::from_millis(1500));
        drop(playing);
        let busy = busy.lock().unwrap().as_millis();
        assert!((180..=800).contains(&busy), "{busy} ms of 1500");
    }

    #[test]
    fn it_stands_still_while_nobody_sees_it() {
        let shown = watch(&[40, 40, 40], Duration::from_millis(1000), false);
        assert!(shown.len() <= 4, "{shown:?}");
        assert!(shown.iter().all(|frame| *frame == shown[0]), "{shown:?}");
    }

    #[test]
    fn only_a_gif_with_several_frames_moves() {
        assert!(moving(picture::tests::gif(8, 8, &[100, 100])).is_some());
        assert!(moving(picture::tests::gif(8, 8, &[100])).is_none());
        assert!(moving(b"GIF89a".to_vec()).is_none());
    }
}
