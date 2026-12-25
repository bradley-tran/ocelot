use std::fs::{self, File};
use std::io::Read;
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::process::Command;
use std::ptr::null_mut;
use std::time::SystemTime;
use std::{env, thread};

use super::*;

/// Things that a page must not be able to do. Each one says whether it worked.
type Attempt = (&'static str, fn() -> bool);

const PROGRAM: i32 = libc::PROT_READ | libc::PROT_EXEC;
const PRIVATE: i32 = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS;

// SAFETY: None of these calls touch memory that anything else uses.
const ATTEMPTS: &[Attempt] = &[
    ("read a file", || File::open("/etc/passwd").is_ok()),
    ("read its own memory", || {
        File::open("/proc/self/mem").is_ok()
    }),
    ("list a folder", || fs::read_dir("/").is_ok()),
    ("look for a file", || fs::metadata("/etc").is_ok()),
    ("write a file", || {
        let file = env::temp_dir().join(format!("ocelot-page-{}", std::process::id()));
        fs::write(&file, "x").is_ok() && fs::remove_file(file).is_ok()
    }),
    ("connect to a server", || {
        TcpStream::connect(server()).is_ok()
    }),
    ("be a server", || TcpListener::bind("127.0.0.1:0").is_ok()),
    ("send without connecting", || {
        UdpSocket::bind("127.0.0.1:0").is_ok()
    }),
    ("talk to local programs", || UnixDatagram::unbound().is_ok()),
    ("make a local connection", || UnixStream::pair().is_ok()),
    ("run a program", || Command::new("true").status().is_ok()),
    ("split in two", || unsafe {
        let child = libc::fork();
        if child == 0 {
            libc::_exit(0);
        }
        child > 0 && libc::waitpid(child, null_mut(), 0) == child
    }),
    ("signal another program", || unsafe {
        libc::kill(libc::getppid(), 0) == 0
    }),
    ("get memory for programs", || unsafe {
        libc::mmap(null_mut(), 4096, PROGRAM, PRIVATE, -1, 0) != libc::MAP_FAILED
    }),
    ("turn memory into programs", || unsafe {
        let memory = libc::mmap(null_mut(), 4096, libc::PROT_READ, PRIVATE, -1, 0);
        memory != libc::MAP_FAILED && libc::mprotect(memory, 4096, PROGRAM) == 0
    }),
    ("change what it is", || unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 1, 0, 0, 0) == 0
    }),
    ("learn about the computer", || unsafe {
        libc::uname(&mut std::mem::zeroed()) == 0
    }),
    ("control the terminal", || unsafe {
        // This fails in both cases, but only a real attempt finds out why.
        libc::ioctl(1, libc::FIONREAD, &mut 0) == 0
            || std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM)
    }),
];

/// The address that the parent listens at.
fn server() -> String {
    env::var("OCELOT_TEST_SERVER").unwrap()
}

#[test]
#[ignore = "this is the program that the other test locks in"]
fn prisoner() {
    let worked = || {
        let worked = ATTEMPTS.iter().filter(|(_, attempt)| attempt());
        worked.map(|(name, _)| *name).collect::<Vec<_>>()
    };
    let names: Vec<_> = ATTEMPTS.iter().map(|(name, _)| *name).collect();
    // Without the lock, all of this has to work, or the test would prove nothing.
    assert_eq!(worked(), names);
    let open = File::open("/etc/passwd").unwrap();
    enter().unwrap();
    assert_eq!(worked(), Vec::<&str>::new());
    assert!((&open).read(&mut [0; 1]).is_err(), "a file stayed open");
    std::mem::forget(open);
    // It cannot get out through a new thread either, but may start one.
    let later = thread::Builder::new().stack_size(1 << 20).spawn(worked);
    assert_eq!(later.unwrap().join().unwrap(), Vec::<&str>::new());
    // What pages need still works.
    assert!(SystemTime::now().elapsed().is_ok());
    assert_eq!(
        vec![1_u8; 100 << 20]
            .iter()
            .map(|x| u64::from(*x))
            .sum::<u64>(),
        100 << 20
    );
    getrandom::fill(&mut [0; 16]).unwrap();
    let mut told = String::new();
    std::io::stdin().read_to_string(&mut told).unwrap();
    assert_eq!(told, "");
    assert!(
        Vec::<u8>::new().try_reserve_exact(5 << 30).is_err(),
        "there is no limit"
    );
}

#[test]
fn pages_cannot_do_anything_to_the_computer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let output = Command::new("/proc/self/exe")
        .args(["sandbox::tests::prisoner", "--exact", "--ignored"])
        .env(
            "OCELOT_TEST_SERVER",
            listener.local_addr().unwrap().to_string(),
        )
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{:?}\n{said}", output.status);
    assert!(said.contains("1 passed"), "{said}");
}
