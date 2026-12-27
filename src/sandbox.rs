//! Takes everything away from the process that runs a page's scripts. A page that finds a mistake in
//! the engine and takes over the process can then still do nothing but talk to Ocelot, which
//! trusts it no more than any other page. The same goes for pictures that are hard to decode.

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};

/// Starts Ocelot again as a process that has nothing but a connection. What it does depends on the
/// first word that it gets.
pub fn start(flag: &str, connection: UnixStream, shows_log: bool) -> io::Result<Child> {
    // This is the running program even if there is a newer one in its place by now.
    let mut command = Command::new("/proc/self/exe");
    command
        .arg(flag)
        // The process has no business knowing the user's name or folders.
        .env_clear()
        .stdin(OwnedFd::from(connection))
        .stdout(Stdio::null())
        .stderr(if shows_log {
            Stdio::inherit()
        } else {
            Stdio::null()
        });
    if cfg!(test) {
        command.args(["--exact", "--ignored"]);
    }
    for name in ["TZ", "RUST_BACKTRACE"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    // The other end of the connection closes when the process ends, because nobody else has it.
    command.spawn()
}

/// Gives up all rights that a page does not need. This has to happen before there are any other
/// threads, because only the current one and those that it starts later are limited.
#[cfg(target_os = "linux")]
pub fn enter() -> Result<(), String> {
    linux::enter().map_err(|error| format!("could not lock the process in: {error}"))
}

/// Other systems have their own ways to do this, which are not supported yet.
#[cfg(not(target_os = "linux"))]
pub fn enter() -> Result<(), String> {
    Err("scripts are only supported on Linux".into())
}

#[cfg(target_os = "linux")]
mod linux {
    use std::error::Error;
    use std::io;

    use landlock::{ABI, Access, AccessFs, AccessNet, Ruleset, RulesetAttr, Scope};
    use libc::{c_int, c_long, c_ulong, rlimit};
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen as Len, SeccompCmpOp as Is, SeccompCondition,
        SeccompFilter, SeccompRule, TargetArch, apply_filter,
    };

    /// How much a page can allocate, so that a broken one cannot take all of the computer's
    /// memory.
    const MEMORY: u64 = 4 << 30;

    /// What a program needs for memory, threads and the time, and to use files that are open.
    const HARMLESS: &[c_long] = &[
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_readv,
        libc::SYS_writev,
        libc::SYS_close,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_brk,
        libc::SYS_futex,
        libc::SYS_set_robust_list,
        libc::SYS_rseq,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_restart_syscall,
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_getpid,
        libc::SYS_gettid,
        libc::SYS_sched_yield,
        libc::SYS_sched_getaffinity,
        libc::SYS_clock_gettime,
        libc::SYS_clock_nanosleep,
        libc::SYS_nanosleep,
        libc::SYS_gettimeofday,
        libc::SYS_getrandom,
        // The filter for this one alone tells programs to use the older way to start threads.
        libc::SYS_clone3,
    ];

    pub fn enter() -> Result<(), Box<dyn Error>> {
        // SAFETY: These calls take numbers, except for `setrlimit`, which only reads the limits
        // that it is given a valid pointer to.
        unsafe {
            // Only the connection to Ocelot and the place for error messages stay open.
            check(libc::close_range(3, c_int::MAX as _, 0))?;
            // Goes away together with Ocelot, however that ends. The system goes by the thread that
            // has started this process, which is the main one.
            let end = libc::SIGKILL as c_ulong;
            check(libc::prctl(libc::PR_SET_PDEATHSIG, end, 0, 0, 0))?;
            // Nobody else may look into the page's memory, and it is not saved after a crash.
            check(libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0))?;
            let limit = |bytes| rlimit {
                rlim_cur: bytes,
                rlim_max: bytes,
            };
            check(libc::setrlimit(libc::RLIMIT_CORE, &limit(0)))?;
            check(libc::setrlimit(libc::RLIMIT_DATA, &limit(MEMORY)))?;
            // Lets everything else on the computer go first, above all the terminal.
            check(libc::setpriority(libc::PRIO_PROCESS, 0, 5))?;
        }
        load_time_zone();
        close_doors()?;
        // The first filter has to go first, because the second one forbids adding more.
        for filter in filters()? {
            apply_filter(&filter)?;
        }
        Ok(())
    }

    fn check(result: c_int) -> io::Result<()> {
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Reads the files that say when the clocks change, which is not possible later.
    fn load_time_zone() {
        unsafe extern "C" {
            fn tzset();
        }
        // SAFETY: There are no other threads that could change the environment at the same time.
        unsafe { tzset() }
    }

    /// Makes all files, network connections and other programs out of reach. Older systems only
    /// know some of this, and then the filters have to be enough.
    fn close_doors() -> Result<(), Box<dyn Error>> {
        let latest = ABI::V6;
        Ruleset::default()
            .handle_access(AccessFs::from_all(latest))?
            .handle_access(AccessNet::from_all(latest))?
            .scope(Scope::from_all(latest))?
            .create()?
            .restrict_self()?;
        Ok(())
    }

    fn filters() -> Result<[BpfProgram; 2], Box<dyn Error>> {
        let arch: TargetArch = std::env::consts::ARCH.try_into()?;
        let refuse = |error: c_int| SeccompAction::Errno(error as u32);
        // Programs only try the older way to start threads if the newer one is not there. This
        // filter cannot look into the newer one, which may do much more.
        let first = SeccompFilter::new(
            [(libc::SYS_clone3, Vec::new())].into(),
            SeccompAction::Allow,
            refuse(libc::ENOSYS),
            arch,
        )?;

        let when = |index, is, value: c_int| {
            let value = u64::from(value as u32);
            SeccompRule::new(vec![SeccompCondition::new(index, Len::Dword, is, value)?])
        };
        let none_of = |bits: c_int| Is::MaskedEq(u64::from(bits as u32));
        // Memory that can be run as a program is only for engines that write programs.
        let no_programs = || when(2, none_of(libc::PROT_EXEC), 0);
        let thread = Is::MaskedEq(libc::CLONE_THREAD as u64);
        let mut rules: Vec<(c_long, Vec<SeccompRule>)> =
            HARMLESS.iter().map(|call| (*call, Vec::new())).collect();
        rules.extend([
            (libc::SYS_mmap, vec![no_programs()?]),
            (libc::SYS_mprotect, vec![no_programs()?]),
            (libc::SYS_clone, vec![when(0, thread, libc::CLONE_THREAD)?]),
            // A program that stops itself because something is wrong uses this.
            (
                libc::SYS_tgkill,
                vec![when(0, Is::Eq, std::process::id() as c_int)?],
            ),
            (libc::SYS_prctl, vec![when(0, Is::Eq, libc::PR_SET_NAME)?]),
        ]);
        let second = SeccompFilter::new(
            rules.into_iter().collect(),
            refuse(libc::EPERM),
            SeccompAction::Allow,
            arch,
        )?;
        Ok([first.try_into()?, second.try_into()?])
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
