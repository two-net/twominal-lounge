//! Takes pictures of what the user shares, only on macOS (SHR-1).
//!
//! The web app could do this by itself, as on Windows. But macOS only tells whoever has asked
//! what the user has chosen, and then the overlay would not know where to go (CUR-8). So this
//! asks, and the web app gets each picture with [`next_picture`]. See `web/src/screen.ts`.
//!
//! The user chooses in a list of the system. That is also why this needs no permission to look
//! at the rest of the screen.

use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_core_foundation::{CGRect, CGSize};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, kCGColorSpaceSRGB,
    kCGDisplayStreamYCbCrMatrix_ITU_R_709_2,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString};
use objc2_screen_capture_kit::*;
use tauri::ipc::Response;
use tauri::{AppHandle, Builder, Manager, State, WebviewWindow, Wry};

use crate::MAIN;
use crate::awake::{Awake, stay_awake};
use crate::overlay::{Source, is_there};

/// How long the user has to choose. Nothing can close the list of the system for them. If this
/// stopped listening while it is still open, a choice would do nothing, and the system would not
/// open another one. So this is only for the case that it does not tell how the list was closed.
const PATIENCE: Duration = Duration::from_secs(10 * 60);

/// How long to wait for a change before the last picture goes out once more. Whoever comes to a
/// share in which nothing moves would not see anything before that.
const REPEAT_INTERVAL: Duration = Duration::from_millis(250);

/// How many pixels a picture has at most, and how many pictures there are in a second. The web
/// app wants the same from browsers (SHR-5).
const MAX_SIZE: (f64, f64) = (1920.0, 1080.0);
const MAX_RATE: i32 = 15;

/// What the user shares now, if there is anything.
#[derive(Default)]
pub struct Capture(Mutex<Option<Share>>);

struct Share {
    latest: Arc<Latest>,
    watcher: Anywhere<Watcher>,
    _awake: Awake,
}

impl Capture {
    fn set(&self, app: &AppHandle, share: Option<Share>) {
        let last = std::mem::replace(&mut *lock(&self.0), share);
        let Some(Share {
            latest, watcher, ..
        }) = last
        else {
            return;
        };
        latest.end();
        // It only fails if the app is closing.
        let _ = app.run_on_main_thread(move || {
            let Anywhere(watcher) = watcher;
            // SAFETY: Nothing else has to be true for these.
            unsafe {
                let picker = SCContentSharingPicker::sharedPicker();
                picker.removeObserver(ProtocolObject::from_ref(&*watcher));
                picker.setActive(false);
            }
        });
    }

    /// Ends the share, or takes the question what to share off the screen.
    pub fn stop(&self, app: &AppHandle) {
        self.set(app, None);
    }

    /// The same, unless the user shares something else by now.
    fn stop_this(&self, app: &AppHandle, latest: &Arc<Latest>) {
        let share = lock(&self.0);
        let is_this = |share: &Share| Arc::ptr_eq(&share.latest, latest);
        let is_current = share.as_ref().is_some_and(is_this);
        drop(share);
        if is_current {
            self.stop(app);
        }
    }

    /// What is shared now, and how large its last picture is on the screen, in points.
    pub fn shown(&self) -> Option<(Source, Option<CGSize>)> {
        let share = lock(&self.0);
        let news = lock(&share.as_ref()?.latest.news);
        news.source.map(|source| (source, news.size))
    }
}

/// Lets the user choose a screen or a window, and begins to take pictures of it. Returns its
/// name for [`crate::overlay::open_overlay`], or nothing if they do not want to.
#[tauri::command]
pub async fn choose_source(
    app: AppHandle,
    capture: State<'_, Capture>,
) -> Result<Option<String>, String> {
    let (answer, answered) = mpsc::sync_channel(1);
    let latest = Arc::new(Latest::new(answer));
    let watcher = Watcher::new(latest.clone());
    let asking = Anywhere(watcher.clone());
    let share = Share {
        latest: latest.clone(),
        watcher: Anywhere(watcher),
        _awake: stay_awake("Others see what the user shares"),
    };
    capture.set(&app, Some(share));
    app.run_on_main_thread(move || ask(asking))
        .map_err(|error| error.to_string())?;
    let answer = tauri::async_runtime::spawn_blocking(move || answered.recv_timeout(PATIENCE));
    match answer.await.map_err(|error| error.to_string())? {
        Ok(Ok(source)) => Ok(Some(source.name())),
        Ok(Err(problem)) => {
            capture.stop_this(&app, &latest);
            Err(problem)
        }
        // They have closed the list, or have not chosen anything.
        Err(_) => {
            capture.stop_this(&app, &latest);
            Ok(None)
        }
    }
}

/// Waits for the next picture. It begins with the width and the height, with 4 bytes each. After
/// that, there is a byte for the brightness of each pixel, and then two for the color of every
/// four of them. This is what browsers call NV12.
///
/// Without a change, only a size of 0 comes after a while. There is nothing at all once the share
/// is over.
#[tauri::command]
pub async fn next_picture(capture: State<'_, Capture>) -> Result<Response, String> {
    let latest = lock(&capture.0).as_ref().map(|share| share.latest.clone());
    let Some(latest) = latest else {
        return Ok(Response::new(Vec::new()));
    };
    let next = tauri::async_runtime::spawn_blocking(move || latest.next());
    let picture = next.await.map_err(|error| error.to_string())?;
    Ok(Response::new(picture))
}

#[tauri::command]
pub fn stop_capture(app: AppHandle, capture: State<Capture>) {
    capture.stop(&app);
}

/// Prepares the app for all of the above.
pub fn set_up(builder: Builder<Wry>) -> Builder<Wry> {
    builder.manage(Capture::default()).setup(|app| {
        if let Some(window) = app.get_webview_window(MAIN) {
            let_pictures_through(&window)?;
        }
        Ok(())
    })
}

/// Makes the web app get pictures as they are. Without this, WebKit does not let a page with an
/// https address use the fast way to this app, because it does not know that nobody can listen
/// in. Tauri would write out every single byte as a number instead, which takes far too long.
fn let_pictures_through(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        // SAFETY: This is a web view on the main thread, and every one has a process pool. That
        // one has the method if it says so, and it takes a string.
        unsafe {
            let view: &NSObject = &*webview.inner().cast();
            let configuration: Retained<NSObject> = msg_send![view, configuration];
            let pool: Retained<NSObject> = msg_send![&configuration, processPool];
            if pool.respondsToSelector(sel!(_registerURLSchemeAsSecure:)) {
                let scheme = NSString::from_str("ipc");
                let _: () = msg_send![&pool, _registerURLSchemeAsSecure: &*scheme];
            }
        }
    })
}

/// Something that the system can use from any thread, and does so by itself.
struct Anywhere<T>(Retained<T>);

// SAFETY: This is only for the classes of ScreenCaptureKit, and for the watcher that it calls.
unsafe impl<T> Send for Anywhere<T> {}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The latest that the system has told about a share.
struct Latest {
    news: Mutex<News>,
    has_changed: Condvar,
}

struct News {
    /// Gone after the first answer, which is what the user has chosen.
    answer: Option<SyncSender<Result<Source, String>>>,
    source: Option<Source>,
    size: Option<CGSize>,
    stream: Option<Anywhere<SCStream>>,
    /// The size of the pictures that the stream should make, in pixels.
    wanted: (usize, usize),
    /// Not there if the web app has it already.
    picture: Option<Vec<u8>>,
    is_over: bool,
}

impl Latest {
    fn new(answer: SyncSender<Result<Source, String>>) -> Self {
        Self {
            news: Mutex::new(News {
                answer: Some(answer),
                source: None,
                size: None,
                stream: None,
                wanted: (0, 0),
                picture: None,
                is_over: false,
            }),
            has_changed: Condvar::new(),
        }
    }

    fn answer(&self, answer: Result<Source, String>) {
        if let Some(sender) = lock(&self.news).answer.take() {
            // Nobody listens if it took too long.
            let _ = sender.try_send(answer);
        }
    }

    /// See [`next_picture`].
    fn next(&self) -> Vec<u8> {
        let is_waiting = |news: &mut News| news.picture.is_none() && !news.is_over;
        let news = lock(&self.news);
        let wait = self
            .has_changed
            .wait_timeout_while(news, REPEAT_INTERVAL, is_waiting);
        let (mut news, _) = wait.unwrap_or_else(PoisonError::into_inner);
        // The system does not tell when a shared window is closed.
        if news.is_over || !news.source.is_some_and(is_there) {
            return Vec::new();
        }
        news.picture.take().unwrap_or_else(|| vec![0; 8])
    }

    /// Nothing leaves this computer from here on.
    fn end(&self) {
        let mut news = lock(&self.news);
        news.is_over = true;
        news.answer = None;
        news.picture = None;
        let stream = news.stream.take();
        drop(news);
        self.has_changed.notify_all();
        if let Some(Anywhere(stream)) = stream {
            // SAFETY: Nothing has to be true for this. It only fails if it has stopped already.
            unsafe { stream.stopCaptureWithCompletionHandler(None) };
        }
    }
}

define_class!(
    /// Hears from the system what the user has chosen, and gets the pictures of it.
    // SAFETY: NSObject has no rules for its subclasses, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Arc<Latest>]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    unsafe impl SCContentSharingPickerObserver for Watcher {
        #[unsafe(method(contentSharingPicker:didUpdateWithFilter:forStream:))]
        fn chosen(
            &self,
            _picker: &SCContentSharingPicker,
            filter: &SCContentFilter,
            _stream: Option<&SCStream>,
        ) {
            self.show(filter);
        }

        #[unsafe(method(contentSharingPicker:didCancelForStream:))]
        fn cancelled(&self, _picker: &SCContentSharingPicker, _stream: Option<&SCStream>) {
            // During a share, the user has only looked at what else there is.
            lock(&self.ivars().news).answer = None;
        }

        #[unsafe(method(contentSharingPickerStartDidFailWithError:))]
        fn failed(&self, error: &NSError) {
            self.ivars().answer(Err(error.to_string()));
        }
    }

    unsafe impl SCStreamOutput for Watcher {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _stream: &SCStream, sample: &CMSampleBuffer, _kind: SCStreamOutputType) {
            self.take(sample);
        }
    }

    unsafe impl SCStreamDelegate for Watcher {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _stream: &SCStream, _error: &NSError) {
            // Most of the time, the user has stopped it in the menu bar.
            lock(&self.ivars().news).is_over = true;
            self.ivars().has_changed.notify_all();
        }
    }
);

/// Shows the list of the system.
fn ask(Anywhere(watcher): Anywhere<Watcher>) {
    // SAFETY: Nothing has to be true for these.
    unsafe {
        let configuration = SCContentSharingPickerConfiguration::new();
        configuration.setAllowedPickerModes(
            SCContentSharingPickerMode::SingleWindow | SCContentSharingPickerMode::SingleDisplay,
        );
        let picker = SCContentSharingPicker::sharedPicker();
        picker.setDefaultConfiguration(&configuration);
        picker.addObserver(ProtocolObject::from_ref(&*watcher));
        picker.setActive(true);
        picker.present();
    }
}

impl Watcher {
    fn new(latest: Arc<Latest>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(latest);
        // SAFETY: NSObject only has this one.
        unsafe { msg_send![super(this), init] }
    }

    /// Begins to take pictures of what the user has chosen, or changes to it during a share.
    fn show(&self, filter: &SCContentFilter) {
        let latest = self.ivars();
        let Some(source) = source_of(filter) else {
            return latest.answer(Err("the system does not tell what was chosen".to_owned()));
        };
        let mut news = lock(&latest.news);
        // The answer can come when nobody waits for it any more.
        if news.is_over {
            return;
        }
        news.source = Some(source);
        news.size = None;
        if let Some(Anywhere(stream)) = &news.stream {
            // SAFETY: Nothing has to be true for this. If it fails, the last one stays.
            return unsafe { stream.updateContentFilter_completionHandler(filter, None) };
        }
        // SAFETY: The watcher stays for as long as the share, and the block takes an error or
        // nothing.
        unsafe {
            let (size, scale) = (filter.contentRect().size, filter.pointPixelScale().into());
            news.wanted = fit(size, scale);
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                filter,
                &configure(news.wanted),
                Some(ProtocolObject::from_ref(self)),
            );
            let queue =
                DispatchQueue::new("com.twominal.lounge.capture", DispatchQueueAttr::SERIAL);
            let added = stream.addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(self),
                SCStreamOutputType::Screen,
                Some(&queue),
            );
            news.stream = Some(Anywhere(stream.clone()));
            drop(news);
            if let Err(error) = added {
                return latest.answer(Err(error.to_string()));
            }
            let latest = latest.clone();
            let started = RcBlock::new(move |error: *mut NSError| {
                latest.answer(match error.as_ref() {
                    Some(error) => Err(error.to_string()),
                    None => Ok(source),
                });
            });
            stream.startCaptureWithCompletionHandler(Some(&started));
        }
    }

    /// Keeps the latest picture for the web app. If it was too slow for the last one, that one is
    /// left out.
    fn take(&self, sample: &CMSampleBuffer) {
        // There is no image if nothing has changed.
        // SAFETY: Nothing has to be true for this.
        let Some(image) = (unsafe { sample.image_buffer() }) else {
            return;
        };
        let Some(frame) = Frame::of(sample) else {
            return;
        };
        let picture = copy(&image, frame.pixels());
        let latest = self.ivars();
        let mut news = lock(&latest.news);
        if news.is_over {
            return;
        }
        news.picture = Some(picture);
        let size = frame.size();
        news.size = Some(size);
        // The window is larger or smaller now, or on another screen.
        let wanted = fit(size, frame.resolution);
        if wanted != news.wanted {
            news.wanted = wanted;
            if let Some(Anywhere(stream)) = &news.stream {
                // SAFETY: Nothing has to be true for this. If it fails, pictures are less sharp.
                unsafe { stream.updateConfiguration_completionHandler(&configure(wanted), None) };
            }
        }
        drop(news);
        latest.has_changed.notify_all();
    }
}

fn source_of(filter: &SCContentFilter) -> Option<Source> {
    // SAFETY: Nothing has to be true for these.
    unsafe {
        if let Some(window) = filter.includedWindows().firstObject()
            && filter.style() == SCShareableContentStyle::Window
        {
            return Some(Source::Window(window.windowID() as isize));
        }
        let display = filter.includedDisplays().firstObject()?;
        Some(Source::Screen(display.displayID()))
    }
}

fn configure((width, height): (usize, usize)) -> Retained<SCStreamConfiguration> {
    // SAFETY: Nothing has to be true for these, and the strings are the ones that they take.
    unsafe {
        let configuration = SCStreamConfiguration::new();
        configuration.setWidth(width);
        configuration.setHeight(height);
        configuration.setMinimumFrameInterval(CMTime::new(1, MAX_RATE));
        configuration.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
        configuration.setColorSpaceName(kCGColorSpaceSRGB);
        configuration.setColorMatrix(kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
        // Viewers see where the user points, also without a cursor of the lounge (CUR-1).
        configuration.setShowsCursor(true);
        configuration
    }
}

/// How many pixels a picture gets for something of this size in points. It is never larger than
/// the original. Two pixels share a color, so the numbers are even.
fn fit(size: CGSize, resolution: f64) -> (usize, usize) {
    let (width, height) = (size.width * resolution, size.height * resolution);
    let scale = (MAX_SIZE.0 / width).min(MAX_SIZE.1 / height).min(1.0);
    // What is left of a whole number after the calculation can be a tiny bit too small.
    let even = |length: f64| ((length * scale / 2.0 + 0.001) as usize * 2).max(2);
    (even(width), even(height))
}

/// What the system tells about an image. Only a part of it is filled if the window has just
/// changed its size.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    /// The part, in points.
    content: CGRect,
    /// How much smaller that is than on the screen.
    scale: f64,
    /// How many pixels a point has.
    resolution: f64,
}

impl Frame {
    fn of(sample: &CMSampleBuffer) -> Option<Self> {
        // SAFETY: This is a list with a dictionary for each image, and there is only one. The
        // values are what the names say, and the function only writes the area.
        unsafe {
            let all = sample.sample_attachments_array(false)?;
            let all: &NSArray<NSDictionary<NSString, NSObject>> = &*(&raw const *all).cast();
            let info = all.firstObject()?;
            let number = |name| {
                Some(
                    info.objectForKey(name)?
                        .downcast::<NSNumber>()
                        .ok()?
                        .as_f64(),
                )
            };
            let area = info.objectForKey(SCStreamFrameInfoContentRect)?;
            let mut content = CGRect::default();
            let is_read = CGRectMakeWithDictionaryRepresentation(
                Some(&*Retained::as_ptr(&area).cast()),
                &mut content,
            );
            let scale = number(SCStreamFrameInfoContentScale)?;
            let resolution = number(SCStreamFrameInfoScaleFactor)?;
            (is_read && scale > 0.0).then_some(Self {
                content,
                scale,
                resolution,
            })
        }
    }

    /// How large it is on the screen, in points.
    fn size(&self) -> CGSize {
        let CGSize { width, height } = self.content.size;
        CGSize::new(width / self.scale, height / self.scale)
    }

    /// The part that is filled: how many pixels are to the left and above, and its size.
    fn pixels(&self) -> [usize; 4] {
        let CGRect { origin, size } = self.content;
        [origin.x, origin.y, size.width, size.height]
            .map(|length| (length * self.resolution / 2.0).round().max(0.0) as usize * 2)
    }
}

/// Copies a part of an image for [`next_picture`]. All numbers are even.
fn copy(image: &CVPixelBuffer, [left, top, width, height]: [usize; 4]) -> Vec<u8> {
    let width = width.min((CVPixelBufferGetWidth(image) & !1).saturating_sub(left));
    let height = height.min((CVPixelBufferGetHeight(image) & !1).saturating_sub(top));
    let mut picture = Vec::with_capacity(8 + width * height * 3 / 2);
    for length in [width, height] {
        picture.extend_from_slice(&(length as u32).to_le_bytes());
    }
    // SAFETY: The image is locked while this reads it, and stays inside of both of its planes:
    // each row has at least as many bytes as the image is wide, and the second plane has a row
    // for every two of the first.
    unsafe {
        CVPixelBufferLockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly);
        for (plane, top, height) in [(0, top, height), (1, top / 2, height / 2)] {
            let start = CVPixelBufferGetBaseAddressOfPlane(image, plane).cast::<u8>();
            let row_length = CVPixelBufferGetBytesPerRowOfPlane(image, plane);
            for row in top..top + height {
                let row = start.add(row * row_length + left);
                picture.extend_from_slice(std::slice::from_raw_parts(row, width));
            }
        }
        CVPixelBufferUnlockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly);
    }
    picture
}

#[cfg(test)]
mod tests {
    use objc2_core_foundation::CGPoint;

    use super::*;

    #[test]
    fn a_picture_is_never_larger_than_it_may_be_or_than_the_original() {
        for (size, resolution, expected) in [
            // A whole screen, which is not as wide as others for its height
            ((1512.0, 982.0), 2.0, (1662, 1080)),
            ((2560.0, 1440.0), 1.0, (1920, 1080)),
            ((3440.0, 1440.0), 1.0, (1920, 802)),
            // Small windows
            ((480.0, 360.0), 2.0, (960, 720)),
            ((481.0, 361.0), 1.0, (480, 360)),
            ((0.4, 0.4), 1.0, (2, 2)),
        ] {
            let (width, height) = size;
            let fitted = fit(CGSize::new(width, height), resolution);
            assert_eq!(fitted, expected, "{size:?} at {resolution}");
        }
    }

    #[test]
    fn only_the_filled_part_of_an_image_counts() {
        // A window that was 480 points wide, and is 760 now
        let content = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(480.0, 265.26));
        let frame = Frame {
            content,
            scale: 480.0 / 760.0,
            resolution: 2.0,
        };
        assert_eq!(frame.pixels(), [0, 0, 960, 530]);
        let size = frame.size();
        assert_eq!((size.width.round(), size.height.round()), (760.0, 420.0));
    }

    #[test]
    fn the_web_app_hears_when_a_share_is_over() {
        let (answer, answered) = mpsc::sync_channel(1);
        let latest = Latest::new(answer);
        latest.end();
        assert!(latest.next().is_empty());
        // Whoever has not chosen yet cannot do it any more.
        assert!(answered.recv().is_err());
    }
}
