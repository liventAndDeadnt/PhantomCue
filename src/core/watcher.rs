use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Zero-dependency, event-driven watcher for a single external script file.
/// Blocks on Windows change notifications (0% idle CPU) and wakes the UI only on file updates.
pub struct FileWatcher {
    pending_text: Arc<Mutex<Option<String>>>,
    watched_path: Option<PathBuf>,
    #[cfg(windows)]
    stop_event: isize,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl FileWatcher {
    pub fn new() -> Self {
        Self {
            pending_text: Arc::new(Mutex::new(None)),
            watched_path: None,
            #[cfg(windows)]
            stop_event: 0,
            handle: None,
        }
    }

    pub fn watched_path(&self) -> Option<&PathBuf> {
        self.watched_path.as_ref()
    }

    pub fn take_reload(&self) -> Option<String> {
        self.pending_text.lock().ok().and_then(|mut g| g.take())
    }

    pub fn stop(&mut self) {
        self.watched_path = None;
        #[cfg(windows)]
        if self.stop_event != 0 {
            unsafe {
                windows_sys::Win32::System::Threading::SetEvent(
                    self.stop_event as windows_sys::Win32::Foundation::HANDLE,
                );
            }
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        #[cfg(windows)]
        if self.stop_event != 0 {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(
                    self.stop_event as windows_sys::Win32::Foundation::HANDLE,
                );
            }
            self.stop_event = 0;
        }
    }

    #[cfg(windows)]
    pub fn watch(&mut self, path: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) {
        use std::os::windows::ffi::OsStrExt;
        use std::time::SystemTime;
        use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
        use windows_sys::Win32::Storage::FileSystem::{
            FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
            FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        };
        use windows_sys::Win32::System::Threading::{
            CreateEventW, WaitForMultipleObjects, INFINITE,
        };

        self.stop();

        let Some(parent) = path.parent().map(PathBuf::from) else {
            return;
        };

        let stop_ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if stop_ev.is_null() {
            return;
        }

        let stop_raw = stop_ev as isize;
        self.stop_event = stop_raw;
        self.watched_path = Some(path.clone());
        let slot = Arc::clone(&self.pending_text);

        let handle = std::thread::spawn(move || {
            let wide_dir: Vec<u16> = parent
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            let filter = FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_FILE_NAME;

            let notif = unsafe { FindFirstChangeNotificationW(wide_dir.as_ptr(), 0, filter) };
            if notif == INVALID_HANDLE_VALUE || notif.is_null() {
                return;
            }

            let mut last_sig: Option<(SystemTime, u64)> = file_signature(&path);
            let handles: [HANDLE; 2] = [stop_raw as HANDLE, notif];

            loop {
                let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                if wait == WAIT_OBJECT_0 {
                    break;
                }
                if wait == WAIT_OBJECT_0 + 1 {
                    // Brief settle for editors that write in two steps (truncate + write).
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    let new_sig = file_signature(&path);
                    if new_sig.is_some() && new_sig != last_sig {
                        if let Ok(content) = std::fs::read_to_string(&path) {
                            last_sig = new_sig;
                            if let Ok(mut guard) = slot.lock() {
                                *guard = Some(content);
                            }
                            wake();
                        }
                    }
                    let cont = unsafe { FindNextChangeNotification(notif) };
                    if cont == 0 {
                        break;
                    }
                } else {
                    break;
                }
            }

            unsafe {
                FindCloseChangeNotification(notif);
            }
        });

        self.handle = Some(handle);
    }

    #[cfg(not(windows))]
    pub fn watch(&mut self, path: PathBuf, _wake: Arc<dyn Fn() + Send + Sync>) {
        self.watched_path = Some(path);
    }
}

impl Drop for FileWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
fn file_signature(path: &PathBuf) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some((modified, meta.len()))
}
