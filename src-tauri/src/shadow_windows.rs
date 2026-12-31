//! Windows side of [`super`]: the pipe client, the helper service and its installer.

use super::Shadow;
use std::collections::BTreeSet;
use std::ffi::{c_void, OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use windows_service::service::{
    ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_CANCELLED, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, SHGetKnownFolderPath, ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};

const SERVICE_NAME: &str = "Easy2BackupSnapshot";
const PIPE_NAME: &str = r"\\.\pipe\Easy2BackupSnapshot";
const HELPER_DIR: &str = "Easy2Backup Snapshot Helper";
const HELPER_EXE: &str = "easy2backup-snapshot-helper.exe";
/// Version the request so that an outdated helper is recognised.
const REQUEST_PREFIX: &str = "SNAPSHOT/1 ";

const ARG_SERVICE: &str = "--snapshot-service";
const ARG_INSTALL: &str = "--install-snapshot-helper";
const ARG_REMOVE: &str = "--remove-snapshot-helper";

/// Full control for SYSTEM and administrators. Signed-in users may query and start it.
const SERVICE_SDDL: &str = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPLOCRRC;;;IU)";
/// Read and write, without the right to create further instances of the pipe.
const PIPE_CLIENT_ACCESS: u32 = 0x0012_019B;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
const DRIVE_REMOTE: u32 = 4;

const MAX_SNAPSHOTS: usize = 4;
const IDLE_EXIT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const POWERSHELL_TIMEOUT: Duration = Duration::from_secs(120);

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn is_winapi_error(error: &windows_service::Error, code: u32) -> bool {
    matches!(error, windows_service::Error::Winapi(e) if e.raw_os_error() == Some(code as i32))
}

/// Describes a service error including the Windows reason behind it.
fn service_error(error: windows_service::Error) -> String {
    match error {
        windows_service::Error::Winapi(e) => e.to_string(),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Client (runs inside the normal, unprivileged app)
// ---------------------------------------------------------------------------

pub fn is_installed() -> bool {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .and_then(|m| m.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS))
        .is_ok()
}

fn start_service() -> Result<(), String> {
    let result = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .and_then(|m| m.open_service(SERVICE_NAME, ServiceAccess::START))
        .and_then(|s| s.start::<&str>(&[]));
    match result {
        Ok(()) => Ok(()),
        Err(e) if is_winapi_error(&e, ERROR_SERVICE_ALREADY_RUNNING) => Ok(()),
        Err(e) if is_winapi_error(&e, ERROR_SERVICE_DOES_NOT_EXIST) => Err(
            "the snapshot helper is not installed (edit this backup job to install it)"
                .to_string(),
        ),
        Err(e) => Err(format!(
            "the snapshot helper could not start ({})",
            service_error(e)
        )),
    }
}

/// Asks the helper for a snapshot of `drive`, starting the helper if necessary.
pub fn acquire(drive: char) -> Result<Shadow, String> {
    let root = wide(format!("{drive}:\\"));
    if unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_REMOTE {
        return Err("it is a network drive, and snapshots only work for this PC's own drives".into());
    }

    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        let opened = OpenOptions::new()
            .access_mode(PIPE_CLIENT_ACCESS)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(PIPE_NAME);
        match opened {
            Ok(mut pipe) => {
                let mut reply = String::new();
                let exchanged = writeln!(pipe, "{REQUEST_PREFIX}{drive}")
                    .and_then(|_| BufReader::new(&pipe).read_line(&mut reply));
                // No reply means the helper was just exiting because it was idle.
                if exchanged.is_ok() && !reply.is_empty() {
                    let reply = reply.trim_end();
                    return match reply.strip_prefix("OK ") {
                        Some(device) => Shadow::new(device, Some(pipe)),
                        None => Err(reply.strip_prefix("ERR ").unwrap_or(reply).to_string()),
                    };
                }
            }
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => start_service()?,
            Err(e) => return Err(format!("the snapshot helper refused the connection ({e})")),
        }
        if Instant::now() > deadline {
            return Err("the snapshot helper did not respond".to_string());
        }
        thread::sleep(Duration::from_millis(250));
    }
}

pub fn request_install() -> Result<(), String> {
    run_elevated(ARG_INSTALL)?;
    if is_installed() {
        Ok(())
    } else {
        Err("The snapshot helper was not installed.".to_string())
    }
}

pub fn request_remove() -> Result<(), String> {
    run_elevated(ARG_REMOVE)
}

/// Runs this program with administrator rights (after Windows asks the user) and waits.
fn run_elevated(arg: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (verb, file, params) = (wide("runas"), wide(&exe), wide(arg));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();

    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            return Err(match GetLastError() {
                ERROR_CANCELLED => "Administrator approval was declined.".to_string(),
                code => format!(
                    "Could not ask for administrator approval: {}",
                    std::io::Error::from_raw_os_error(code as i32)
                ),
            });
        }
        let mut code = 1u32;
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        match code {
            0 => Ok(()),
            EXIT_COPY_FAILED => Err("The snapshot helper's files could not be updated.".into()),
            _ => Err("Windows did not accept the snapshot helper service.".into()),
        }
    }
}

// ---------------------------------------------------------------------------
// Installer (runs elevated, once)
// ---------------------------------------------------------------------------

const EXIT_COPY_FAILED: u32 = 2;
const EXIT_SERVICE_FAILED: u32 = 3;

/// Handles the helper's command-line modes. Returns an exit code if one applied.
pub fn handle_helper_args() -> Option<i32> {
    let code = match std::env::args().nth(1)?.as_str() {
        ARG_SERVICE => match service_dispatcher::start(SERVICE_NAME, ffi_service_main) {
            Ok(()) => 0,
            Err(_) => EXIT_SERVICE_FAILED,
        },
        ARG_INSTALL => install().err().unwrap_or(0),
        ARG_REMOVE => remove().err().unwrap_or(0),
        _ => return None,
    };
    Some(code as i32)
}

/// Program Files as Windows defines it, not from the caller-controlled environment.
fn helper_dir() -> Option<PathBuf> {
    let mut raw = null_mut();
    unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut raw) == 0;
        let path = ok.then(|| {
            let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len)))
        });
        CoTaskMemFree(raw as *const c_void);
        path.map(|p| p.join(HELPER_DIR))
    }
}

fn system_dir() -> PathBuf {
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    PathBuf::from(OsString::from_wide(&buf[..len.min(buf.len())]))
}

/// Stops and unregisters the service if present, and waits until it is gone.
fn unregister(manager: &ServiceManager) -> Result<(), u32> {
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE;
    let service = match manager.open_service(SERVICE_NAME, access) {
        Ok(s) => s,
        Err(e) if is_winapi_error(&e, ERROR_SERVICE_DOES_NOT_EXIST) => return Ok(()),
        Err(_) => return Err(EXIT_SERVICE_FAILED),
    };
    let _ = service.stop();
    for _ in 0..120 {
        match service.query_status() {
            Ok(s) if s.current_state != ServiceState::Stopped => {
                thread::sleep(Duration::from_millis(500))
            }
            _ => break,
        }
    }
    service.delete().map_err(|_| EXIT_SERVICE_FAILED)?;
    drop(service);
    for _ in 0..40 {
        match manager.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS) {
            Err(_) => return Ok(()),
            Ok(_) => thread::sleep(Duration::from_millis(250)),
        }
    }
    Err(EXIT_SERVICE_FAILED)
}

fn install() -> Result<(), u32> {
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(|_| EXIT_SERVICE_FAILED)?;
    unregister(&manager)?;

    let dir = helper_dir().ok_or(EXIT_COPY_FAILED)?;
    let exe = dir.join(HELPER_EXE);
    fs::create_dir_all(&dir).map_err(|_| EXIT_COPY_FAILED)?;
    let source = std::env::current_exe().map_err(|_| EXIT_COPY_FAILED)?;
    // The old process can hold its file for a moment after the service stops.
    let mut copied = fs::copy(&source, &exe);
    for _ in 0..20 {
        if copied.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(250));
        copied = fs::copy(&source, &exe);
    }
    copied.map_err(|_| EXIT_COPY_FAILED)?;

    let service = manager
        .create_service(
            &ServiceInfo {
                name: SERVICE_NAME.into(),
                display_name: "Easy2Backup Snapshot Helper".into(),
                service_type: ServiceType::OWN_PROCESS,
                start_type: ServiceStartType::OnDemand,
                error_control: ServiceErrorControl::Normal,
                executable_path: exe,
                launch_arguments: vec![ARG_SERVICE.into()],
                dependencies: vec![],
                account_name: None, // LocalSystem
                account_password: None,
            },
            ServiceAccess::CHANGE_CONFIG | ServiceAccess::DELETE,
        )
        .map_err(|_| EXIT_SERVICE_FAILED)?;
    let _ = service.set_description(
        "Makes temporary Windows snapshots so Easy2Backup can copy files that are in use. \
         Runs only during a backup.",
    );

    // Let signed-in users start it; everything else stays with administrators.
    let secured = Command::new(system_dir().join("sc.exe"))
        .args(["sdset", SERVICE_NAME, SERVICE_SDDL])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());
    if !secured {
        let _ = service.delete();
        return Err(EXIT_SERVICE_FAILED);
    }
    Ok(())
}

fn remove() -> Result<(), u32> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|_| EXIT_SERVICE_FAILED)?;
    unregister(&manager)?;
    let dir = helper_dir().ok_or(EXIT_COPY_FAILED)?;
    for _ in 0..20 {
        let _ = fs::remove_file(dir.join(ACTIVE_FILE));
        let _ = fs::remove_file(dir.join(HELPER_EXE));
        if !dir.join(HELPER_EXE).exists() {
            let _ = fs::remove_dir(&dir);
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    Err(EXIT_COPY_FAILED)
}

// ---------------------------------------------------------------------------
// Service (runs as LocalSystem while a backup needs it)
// ---------------------------------------------------------------------------

/// Lists the helper's own snapshots, so leftovers from a power cut can be removed.
const ACTIVE_FILE: &str = "active.txt";

define_windows_service!(ffi_service_main, service_main);

fn service_main(_args: Vec<OsString>) {
    let (stop_tx, stop_rx) = channel();
    let handler = move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop_tx.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let Ok(status) = service_control_handler::register(SERVICE_NAME, handler) else {
        return;
    };
    let report = |state, exit_code| {
        let _ = status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: ServiceExitCode::Win32(exit_code),
            checkpoint: 0,
            wait_hint: if state == ServiceState::StopPending {
                Duration::from_secs(30)
            } else {
                Duration::ZERO
            },
            process_id: None,
        });
    };

    let helper = Arc::new(Helper::new());
    let first = match create_pipe(true) {
        Ok(p) => p,
        Err(code) => return report(ServiceState::Stopped, code),
    };
    report(ServiceState::Running, 0);

    let accepting = helper.clone();
    thread::spawn(move || accept_loop(accepting, first));
    let cleaning = helper.clone();
    thread::spawn(move || cleaning.remove_leftovers());

    loop {
        match stop_rx.recv_timeout(Duration::from_secs(5)) {
            Err(RecvTimeoutError::Timeout) if !helper.is_idle() => {}
            _ => break,
        }
    }
    report(ServiceState::StopPending, 0);
    helper.release_all();
    report(ServiceState::Stopped, 0);
}

struct Sessions {
    open: usize,
    last_used: Instant,
}

struct Helper {
    sessions: Mutex<Sessions>,
    /// IDs of snapshots this process created and has not removed yet.
    active: Mutex<BTreeSet<String>>,
    /// IDs recorded by an earlier process that ended without cleaning up.
    leftovers: Mutex<BTreeSet<String>>,
    record: Option<PathBuf>,
}

impl Helper {
    fn new() -> Self {
        let record = helper_dir().map(|d| d.join(ACTIVE_FILE));
        let leftovers = record
            .as_deref()
            .and_then(|p| fs::read_to_string(p).ok())
            .map(|text| text.lines().filter(|l| is_snapshot_id(l)).map(String::from).collect())
            .unwrap_or_default();
        Self {
            sessions: Mutex::new(Sessions { open: 0, last_used: Instant::now() }),
            active: Mutex::default(),
            leftovers: Mutex::new(leftovers),
            record,
        }
    }

    fn is_idle(&self) -> bool {
        let sessions = lock(&self.sessions);
        sessions.open == 0 && sessions.last_used.elapsed() > IDLE_EXIT
    }

    fn save_record(&self) {
        let active = lock(&self.active);
        let leftovers = lock(&self.leftovers);
        let ids: Vec<&str> = active.union(&leftovers).map(String::as_str).collect();
        if let Some(path) = &self.record {
            let _ = fs::write(path, ids.join("\n"));
        }
    }

    fn remove_leftovers(&self) {
        let ids = lock(&self.leftovers).clone();
        for id in ids {
            if delete_snapshot(&id).is_ok() {
                lock(&self.leftovers).remove(&id);
                self.save_record();
            }
        }
    }

    fn release(&self, id: &str) {
        // Taking the ID out first means only one caller ever deletes it.
        if !lock(&self.active).remove(id) {
            return;
        }
        if delete_snapshot(id).is_err() {
            lock(&self.leftovers).insert(id.to_string());
        }
        self.save_record();
    }

    fn release_all(&self) {
        let ids = lock(&self.active).clone();
        for id in ids {
            self.release(&id);
        }
    }

    /// Serves one connection: makes a snapshot and keeps it until the client leaves.
    fn serve(&self, mut pipe: File) {
        let mut request = String::new();
        let read = BufReader::new((&pipe).take(64)).read_line(&mut request);
        let drive = match (read, parse_request(&request)) {
            (Ok(_), Some(drive)) => drive,
            _ => {
                let _ = writeln!(pipe, "ERR the snapshot helper is outdated; install it again");
                return wait_for_disconnect(pipe);
            }
        };
        match create_snapshot(drive) {
            Ok((id, device)) => {
                lock(&self.active).insert(id.clone());
                self.save_record();
                if writeln!(pipe, "OK {device}").is_ok() {
                    wait_for_disconnect(pipe);
                }
                self.release(&id);
            }
            Err(reason) => {
                let _ = writeln!(pipe, "ERR {}", reason.replace(['\r', '\n'], " "));
                wait_for_disconnect(pipe);
            }
        }
    }
}

/// Blocks until the client closes its end. Closing first could discard our reply.
fn wait_for_disconnect(mut pipe: File) {
    let mut buf = [0u8; 16];
    while matches!(pipe.read(&mut buf), Ok(n) if n > 0) {}
}

fn accept_loop(helper: Arc<Helper>, first: File) {
    let mut next = Some(first);
    loop {
        let pipe = match next.take().map_or_else(|| create_pipe(false), Ok) {
            Ok(p) => p,
            Err(_) => {
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        use std::os::windows::io::AsRawHandle;
        let connected = unsafe {
            ConnectNamedPipe(pipe.as_raw_handle() as HANDLE, null_mut()) != 0
                || GetLastError() == ERROR_PIPE_CONNECTED
        };
        if !connected {
            continue;
        }

        let mut sessions = lock(&helper.sessions);
        if sessions.open >= MAX_SNAPSHOTS {
            drop(sessions);
            let mut pipe = pipe;
            let _ = writeln!(pipe, "ERR too many backups are using snapshots at once");
            thread::spawn(move || wait_for_disconnect(pipe));
            continue;
        }
        sessions.open += 1;
        drop(sessions);
        let helper = helper.clone();
        thread::spawn(move || {
            helper.serve(pipe);
            let mut sessions = lock(&helper.sessions);
            sessions.open -= 1;
            sessions.last_used = Instant::now();
        });
    }
}

fn create_pipe(first: bool) -> Result<File, u32> {
    let sddl = wide(format!(
        "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;{PIPE_CLIENT_ACCESS:#x};;;IU)"
    ));
    let name = wide(PIPE_NAME);
    let mut descriptor = null_mut();
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(GetLastError());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        // Being the first instance proves no other program is posing as the helper.
        let first_flag = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | first_flag,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            512,
            512,
            0,
            &attributes,
        );
        let error = GetLastError();
        LocalFree(descriptor);
        if handle == INVALID_HANDLE_VALUE {
            return Err(error);
        }
        Ok(File::from_raw_handle(handle as _))
    }
}

fn parse_request(request: &str) -> Option<char> {
    let drive = request.strip_prefix(REQUEST_PREFIX)?.trim_end();
    match drive.as_bytes() {
        [letter] if letter.is_ascii_uppercase() => Some(*letter as char),
        _ => None,
    }
}

/// Accepts only `{8-4-4-4-12}` hex IDs, because IDs become part of a script.
fn is_snapshot_id(id: &str) -> bool {
    id.strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .is_some_and(|s| s.len() == 36 && uuid::Uuid::try_parse(s).is_ok())
}

/// Runs a fixed script with Windows PowerShell and returns its trimmed output.
fn powershell(script: &str) -> Result<String, String> {
    let exe = system_dir().join(Path::new(r"WindowsPowerShell\v1.0\powershell.exe"));
    let mut child = Command::new(exe)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Windows PowerShell could not start ({e})"))?;

    let deadline = Instant::now() + POWERSHELL_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Windows took too long to answer".to_string());
            }
        }
    };
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut output);
    }
    let output = output.trim().to_string();
    match (status.success(), output.is_empty()) {
        (true, _) => Ok(output),
        (false, false) => Err(output),
        (false, true) => Err("Windows reported an unknown error".to_string()),
    }
}

fn create_snapshot(drive: char) -> Result<(String, String), String> {
    // Return value 9 means another program is making a snapshot, so try again.
    let output = powershell(&format!(
        "$ErrorActionPreference = 'Stop'; try {{
            for ($i = 0; $i -lt 6; $i++) {{
                $r = Invoke-CimMethod -ClassName Win32_ShadowCopy -MethodName Create -Arguments @{{ Volume = '{drive}:\\'; Context = 'ClientAccessible' }}
                if ($r.ReturnValue -ne 9) {{ break }}
                Start-Sleep -Seconds 5
            }}
            if ($r.ReturnValue -ne 0) {{ 'Windows could not make a snapshot of this drive (code {{0}})' -f $r.ReturnValue; exit 1 }}
            $s = Get-CimInstance Win32_ShadowCopy | Where-Object ID -eq $r.ShadowID
            '{{0}}|{{1}}' -f $s.ID, $s.DeviceObject
        }} catch {{ $_.Exception.Message; exit 1 }}"
    ))?;
    match output.split_once('|') {
        Some((id, device)) if is_snapshot_id(id) => Ok((id.to_string(), device.to_string())),
        _ => Err("Windows returned an unexpected snapshot description".to_string()),
    }
}

/// Removes one snapshot by ID. Succeeds if it no longer exists.
fn delete_snapshot(id: &str) -> Result<(), String> {
    if !is_snapshot_id(id) {
        return Err("invalid snapshot ID".to_string());
    }
    powershell(&format!(
        "$ErrorActionPreference = 'Stop'; try {{
            Get-CimInstance Win32_ShadowCopy | Where-Object ID -eq '{id}' | Remove-CimInstance
        }} catch {{ $_.Exception.Message; exit 1 }}"
    ))
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_exact_requests_and_ids() {
        assert_eq!(parse_request("SNAPSHOT/1 C\n"), Some('C'));
        for bad in ["SNAPSHOT/1 c\n", "SNAPSHOT/1 C'; x\n", "SNAPSHOT/2 C\n", "DELETE C\n", ""] {
            assert_eq!(parse_request(bad), None, "{bad}");
        }
        assert!(is_snapshot_id("{7B9071BE-8296-4527-B28F-E03B1B2C8386}"));
        for bad in ["", "{}", "7B9071BE-8296-4527-B28F-E03B1B2C8386", "{7B9071BE' ; exit; '-B28F-E03B1B2C8386}"] {
            assert!(!is_snapshot_id(bad), "{bad}");
        }
    }
}
