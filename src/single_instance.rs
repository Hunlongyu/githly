use crate::i18n::messages;
use anyhow::{Context as _, Result, ensure};
use async_channel::{Receiver, Sender};
use std::{
    ffi::OsString,
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, ERROR_INVALID_PARAMETER, GetLastError, HWND, LPARAM, LRESULT,
            WAIT_OBJECT_0, WPARAM,
        },
        System::{
            DataExchange::COPYDATASTRUCT,
            Threading::{
                CreateMutexW, GetCurrentThreadId, OpenProcess, PROCESS_SYNCHRONIZE,
                WaitForSingleObject,
            },
        },
        UI::{
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const MUTEX: PCWSTR = w!("Local\\Hunlongyu.Githly.Instance");
const WINDOW_MARKER: PCWSTR = w!("Hunlongyu.Githly.LaunchWindow");
const LAUNCH: usize = 0x47495448;
const MAX_PATH_UNITS: usize = 32767;

// HWNDs of windows declared in NSH are private to its platform thread.
// Publish a hidden, top-level IPC endpoint so previously released Githly
// executables can still discover it with EnumWindows and exchange WM_COPYDATA.
struct Relay {
    window: usize,
    thread_id: u32,
    thread: Option<thread::JoinHandle<()>>,
}

impl Relay {
    fn start(sender: Sender<Launch>) -> io::Result<Self> {
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("launch-listener".into())
            .spawn(move || {
                // STATIC is a predefined Win32 class. No WS_VISIBLE, no taskbar
                // presence, and no relationship to NSH's actual application window.
                let window = unsafe {
                    CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                        w!("STATIC"),
                        ptr::null(),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null(),
                    )
                };
                if window.is_null() {
                    let _ = ready.send(Err(io::Error::last_os_error()));
                    return;
                }
                // The thread owns sender until after DestroyWindow; the subclass
                // only borrows it on this thread during SendMessage/DispatchMessage.
                let data = &sender as *const Sender<Launch> as usize;
                if unsafe { SetWindowSubclass(window, Some(receive), LAUNCH, data) } == 0 {
                    let error = io::Error::last_os_error();
                    unsafe { DestroyWindow(window) };
                    let _ = ready.send(Err(error));
                    return;
                }
                if ready
                    .send(Ok((window as usize, unsafe { GetCurrentThreadId() })))
                    .is_ok()
                {
                    let mut message = MSG::default();
                    while unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) } > 0 {
                        unsafe { DispatchMessageW(&message) };
                    }
                }
                unsafe { DestroyWindow(window) };
            })?;
        let (window, thread_id) = started.recv().map_err(io::Error::other)??;
        Ok(Self {
            window,
            thread_id,
            thread: Some(thread),
        })
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        // Destroy the endpoint on the thread that created it before the
        // named mutex is released and a different instance can claim it.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Launch {
    project: Option<PathBuf>,
    accepted: mpsc::Sender<()>,
}

pub struct Launches(Receiver<Launch>);

impl Launches {
    pub fn listen(self, open: impl Fn(Option<PathBuf>) + 'static) {
        nsh_core::prelude::spawn(async move {
            while let Ok(launch) = self.0.recv().await {
                // An expired request must not load a repository later.
                if launch.accepted.send(()).is_ok() {
                    open(launch.project);
                }
            }
        });
    }
}

pub struct Instance {
    requests: Receiver<Launch>,
    _relay: Relay,
    _lock: OwnedHandle,
}

impl Instance {
    fn start(lock: OwnedHandle) -> Result<Self> {
        let (sender, requests) = async_channel::bounded(32);
        let relay = Relay::start(sender)?;
        let window = relay.window as HWND;
        if unsafe { SetPropW(window, WINDOW_MARKER, window) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(Self {
            requests,
            _relay: relay,
            _lock: lock,
        })
    }

    pub fn launches(&self) -> Launches {
        Launches(self.requests.clone())
    }
}

// NSH normally waits inside run_app, which is after our instance check.
// A portable update starts the replacement with this same environment flag.
fn wait_for_restart() -> Result<()> {
    let Some(pid) = nsh_core::restart::wait_for_pid() else {
        return Ok(());
    };
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if raw.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(()); // the previous process has already exited
        }
        return Err(error.into());
    }
    let _process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let timeout = nsh_core::restart::WAIT_LIMIT.as_millis() as u32;
    ensure!(
        unsafe { WaitForSingleObject(raw, timeout) } == WAIT_OBJECT_0,
        messages().instance_unresponsive()
    );
    Ok(())
}

pub fn claim_or_forward(project: Option<&Path>) -> Result<Option<Instance>> {
    wait_for_restart()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let raw = unsafe { CreateMutexW(ptr::null(), 0, MUTEX) };
        if raw.is_null() {
            return Err(io::Error::last_os_error()).context(messages().instance_lock());
        }
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let guard = unsafe { OwnedHandle::from_raw_handle(raw) };
        if !exists {
            return Instance::start(guard).map(Some);
        }
        // Do not keep an exiting instance's mutex alive while looking for its window.
        drop(guard);
        let mut hwnd: HWND = ptr::null_mut();
        unsafe { EnumWindows(Some(find_window), (&mut hwnd as *mut HWND) as LPARAM) };
        if !hwnd.is_null() {
            forward(hwnd, project)?;
            return Ok(None);
        }
        ensure!(Instant::now() < deadline, messages().instance_not_ready());
        std::thread::sleep(Duration::from_millis(50));
    }
}

unsafe extern "system" fn find_window(hwnd: HWND, result: LPARAM) -> i32 {
    if unsafe { GetPropW(hwnd, WINDOW_MARKER) } == hwnd {
        unsafe { *(result as *mut HWND) = hwnd };
        return 0;
    }
    1
}

fn forward(hwnd: HWND, project: Option<&Path>) -> Result<()> {
    let path = project.map(std::path::absolute).transpose()?;
    let units: Vec<u16> = path
        .as_deref()
        .unwrap_or(Path::new(""))
        .as_os_str()
        .encode_wide()
        .collect();
    ensure!(units.len() <= MAX_PATH_UNITS, messages().path_too_long());
    let packet = COPYDATASTRUCT {
        dwData: LAUNCH,
        cbData: (units.len() * 2) as u32,
        lpData: units.as_ptr().cast_mut().cast(),
    };
    let mut accepted = 0;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        AllowSetForegroundWindow(pid);
        if SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            0,
            (&packet as *const _) as LPARAM,
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            5000,
            &mut accepted,
        ) == 0
        {
            return Err(io::Error::last_os_error()).context(messages().instance_unresponsive());
        }
    }
    ensure!(accepted == 1, messages().launch_rejected());
    Ok(())
}

unsafe extern "system" fn receive(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    if message == WM_COPYDATA && lparam != 0 {
        // WM_COPYDATA owns both buffers for this synchronous call only.
        let packet = unsafe { &*(lparam as *const COPYDATASTRUCT) };
        if packet.dwData == LAUNCH {
            let bytes = packet.cbData as usize;
            let project = if bytes == 0 {
                None
            } else {
                if !bytes.is_multiple_of(2) || bytes > MAX_PATH_UNITS * 2 || packet.lpData.is_null()
                {
                    return 0;
                }
                let bytes =
                    unsafe { std::slice::from_raw_parts(packet.lpData.cast::<u8>(), bytes) };
                let units: Vec<_> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .collect();
                let path = PathBuf::from(OsString::from_wide(&units));
                if !path.is_absolute() || units.contains(&0) {
                    return 0;
                }
                Some(path)
            };
            let sender = unsafe { &*(data as *const Sender<Launch>) };
            let (accepted, reply) = mpsc::channel();
            return (sender.try_send(Launch { project, accepted }).is_ok()
                && reply.recv_timeout(Duration::from_secs(4)).is_ok())
                as LRESULT;
        }
    }
    if message == WM_CLOSE {
        return 0;
    }
    if message == WM_NCDESTROY {
        unsafe { RemovePropW(window, WINDOW_MARKER) };
    }
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn find_test_endpoint(window: HWND, data: LPARAM) -> i32 {
        let sought = unsafe { &mut *(data as *mut HWND) };
        if *sought == window {
            *sought = ptr::null_mut();
            return 0;
        }
        1
    }

    #[test]
    fn legacy_packet_round_trips_non_unicode_and_rejects_unaccepted_launches() {
        let (send, requests) = async_channel::bounded::<Launch>(1);
        // The test endpoint has no public marker and never acquires the production mutex.
        let relay = Relay::start(send).unwrap();
        let mut sought = relay.window as HWND;
        unsafe {
            EnumWindows(
                Some(find_test_endpoint),
                (&mut sought as *mut HWND) as LPARAM,
            )
        };
        assert!(
            sought.is_null(),
            "legacy EnumWindows must enumerate the relay"
        );
        let path = PathBuf::from(OsString::from_wide(&[67, 58, 92, 0xd800, 65]));
        thread::scope(|scope| {
            let listener = scope.spawn(|| {
                let launch = requests.recv_blocking().unwrap();
                assert_eq!(launch.project.as_deref(), Some(path.as_path()));
                launch.accepted.send(()).unwrap();
                let launch = requests.recv_blocking().unwrap();
                assert!(launch.project.is_none());
                launch.accepted.send(()).unwrap();
                drop(requests.recv_blocking().unwrap());
            });
            forward(relay.window as HWND, Some(&path)).unwrap();
            forward(relay.window as HWND, None).unwrap();
            assert!(forward(relay.window as HWND, None).is_err());
            listener.join().unwrap();
        });
    }
}
