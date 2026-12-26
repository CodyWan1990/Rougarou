use std::{
    io,
    sync::{Mutex, MutexGuard},
};

/// Tells a restarted shell that the session is still locked.
pub const LOCKED: &str = "ROUGAROU_LOCKED";
/// Set for the first shell of a session: the app ids to start again, one per line.
pub const RESTORE: &str = "ROUGAROU_RESTORE";

/// Live children, so logging out does not leave them behind holding the login
/// session open.
///
/// The `Child` handles are owned, not just their pids: an unwaited handle
/// keeps the pid reserved, so there is no window in which a dead child's pid
/// could be reused by something else and signalled at shutdown.
static CHILDREN: Mutex<Vec<std::process::Child>> = Mutex::new(Vec::new());

pub fn push_child(child: std::process::Child) {
    children().push(child);
}

pub fn children() -> MutexGuard<'static, Vec<std::process::Child>> {
    CHILDREN.lock().unwrap_or_else(|error| error.into_inner())
}

/// Drop the children that have already exited.
///
/// Called from the config-reload fallback timer, which replaced spawning a
/// dedicated thread per child whose only job was to sit in `wait`.
pub fn reap_children() {
    children().retain_mut(|child| matches!(child.try_wait(), Ok(None)));
}

/// Deny same-user ptrace and suppress core dumps.
///
/// Rougarou holds every window's pixels, the clipboard, and the merged config in one
/// address space, and none of the allowlists mean anything to something reading
/// that memory directly. `ptrace(2)` access rule (4) denies a tracer without
/// `CAP_SYS_PTRACE` when the target is not dumpable, and a non-dumpable process
/// writes no core - so this one call closes both paths without a seccomp filter
/// or an LSM policy. It matters more since `panic = "abort"`: aborting is right
/// for the DRM state, but it is also what would hand a core dump full of window
/// contents to `systemd-coredump`.
///
/// Children are unaffected - `dumpable` resets to 1 on `execve`, so a terminal
/// spawned from a binding is as debuggable as it ever was. Note that
/// `PR_SET_NO_NEW_PRIVS` is deliberately *not* set alongside this: that one *is*
/// inherited, and would break `sudo` and `pkexec` in every such terminal.
///
/// `ROUGAROU_DUMPABLE` is the escape hatch for attaching a debugger to Rougarou itself.
/// Disable core dumps and same-user ptrace unconditionally (used by password helpers).
pub fn restrict_process_memory_strict() {
    // SAFETY: `PR_SET_DUMPABLE` takes no pointers and touches only this
    // process's own credentials.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        tracing::warn!(
            error = %io::Error::last_os_error(),
            "could not disable core dumps and debugger attach"
        );
    }
}

pub fn restrict_process_memory() {
    if std::env::var_os("ROUGAROU_DUMPABLE").is_some() {
        tracing::warn!("ROUGAROU_DUMPABLE is set; core dumps and debugger attach are permitted");
        return;
    }
    restrict_process_memory_strict();
}

/// The path of this program, to write into a shortcut. The system adds a word to it once an update replaced the file.
pub fn own_path() -> std::io::Result<String> {
    let path = std::env::current_exe()?.to_string_lossy().into_owned();
    Ok(installed(&path).unwrap_or(&path).into())
}

/// Where the new program is, if the link of a running one says that it was replaced.
pub fn installed(link: &str) -> Option<&str> {
    link.strip_suffix(" (deleted)")
}

#[test]
fn a_replaced_program_is_still_found() {
    assert_eq!(installed("/usr/bin/rougarou (deleted)"), Some("/usr/bin/rougarou"));
    assert_eq!(installed("/usr/bin/rougarou"), None);
}
