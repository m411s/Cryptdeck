//! Keeps passwords and keyfile contents from lingering in memory.
//!
//! Cryptdeck's own types wipe themselves, but the text input and the D-Bus
//! library make copies that Cryptdeck can't reach. So everything on the heap
//! is overwritten when it's freed, whoever allocated it. Copies on the stack
//! or in swap space aren't covered.

use std::alloc::{GlobalAlloc, Layout, System};

/// The system allocator, but freed memory is overwritten with zeros first.
struct WipeOnFree;

#[global_allocator]
static ALLOCATOR: WipeOnFree = WipeOnFree;

// SAFETY: passes every call on to the system allocator unchanged. The wipe
// stays inside the block, which the caller has given up. `realloc` keeps its
// default (allocate, copy, `dealloc`), so the old block is wiped as well.
unsafe impl GlobalAlloc for WipeOnFree {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe {
            ptr.write_bytes(0, layout.size());
            // Empty, but the compiler must assume it reads the zeros. Without
            // it, writing to memory that's about to be freed is optimised away.
            std::arch::asm!("/* {0} */", in(reg) ptr, options(nostack, preserves_flags));
            System.dealloc(ptr, layout);
        }
    }
}

/// Stop the system from saving Cryptdeck's memory to disk if it crashes.
///
/// `PR_SET_DUMPABLE` would also do that, but desktop portals then can't
/// identify Cryptdeck, and its file dialogs need them.
#[cfg(unix)]
pub fn disable_core_dumps() {
    // Linux hands a crash to the system's crash handler even at 0. Only 1
    // stops that too (do_coredump in the kernel's fs/coredump.c), and it's
    // too small for a dump file.
    let wanted = if cfg!(target_os = "linux") { 1 } else { 0 };
    // SAFETY: both calls only access `limit`, which outlives them.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_CORE, &mut limit) == 0 {
            // Only the soft limit, so programs started from here can raise it.
            limit.rlim_cur = limit.rlim_max.min(wanted);
            libc::setrlimit(libc::RLIMIT_CORE, &limit);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::{Read, Seek, SeekFrom};
    use std::sync::Mutex;

    /// Held during a search. Tests run in parallel, and a search copies all
    /// memory, so it would find the copy that another one is just making.
    static SEARCH: Mutex<()> = Mutex::new(());

    /// How often `needle ^ 0xff` is in this process's writable memory. The
    /// needle is stored inverted, so that it doesn't find itself.
    fn count_in_memory(inverted: &[u8]) -> usize {
        // Declared first, so that it's released after `chunk` is wiped.
        let _search = SEARCH.lock().unwrap();
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let mut mem = std::fs::File::open("/proc/self/mem").unwrap();
        let mut found = 0;
        let mut chunk = Vec::new();
        for line in maps.lines() {
            let mut fields = line.split_whitespace();
            let (range, access) = (fields.next().unwrap(), fields.next().unwrap());
            if !access.starts_with("rw") {
                continue;
            }
            let (start, end) = range.split_once('-').unwrap();
            let start = u64::from_str_radix(start, 16).unwrap();
            let end = u64::from_str_radix(end, 16).unwrap();
            chunk.clear();
            if mem.seek(SeekFrom::Start(start)).is_err()
                || (&mem).take(end - start).read_to_end(&mut chunk).is_err()
            {
                continue;
            }
            // Inverted only to compare: inverting `chunk` itself would turn its
            // copy of `inverted` into the needle, for the next region to find.
            found += chunk
                .windows(inverted.len())
                .filter(|w| w.iter().zip(inverted).all(|(a, b)| a ^ 0xff == *b))
                .count();
        }
        found
    }

    /// The needle with something in front: free() itself overwrites the
    /// start of a block, which would hide a missing wipe.
    fn secret(inverted: &[u8]) -> String {
        let needle = inverted.iter().map(|b| b ^ 0xff);
        String::from_utf8([b'.'; 64].into_iter().chain(needle).collect()).unwrap()
    }

    fn inverted(tag: &str) -> Vec<u8> {
        tag.bytes()
            .chain(*b"-9f3c61d07ab24e58-not-a-real-secret")
            .map(|b| b ^ 0xff)
            .collect()
    }

    #[test]
    fn freed_memory_is_wiped() {
        let inverted = inverted("heap");
        let password = secret(&inverted);
        assert!(count_in_memory(&inverted) > 0, "the search doesn't work");
        // Growing moves the text to a new block and frees the old one.
        let mut grown = password.clone();
        grown.reserve(100_000);
        drop((password, grown));
        assert_eq!(count_in_memory(&inverted), 0);
    }

    /// The copy in the message to udisks, which only zbus can reach.
    #[test]
    fn dbus_messages_are_wiped() {
        let inverted = inverted("dbus");
        let password = secret(&inverted);
        let keyfiles = zbus::zvariant::Value::from(vec![password.clone().into_bytes()]);
        let message = zbus::message::Message::method_call("/", "Unlock")
            .unwrap()
            .build(&(&password, keyfiles))
            .unwrap();
        assert!(count_in_memory(&inverted) > 1);
        drop((password, message));
        assert_eq!(count_in_memory(&inverted), 0);
    }

    #[test]
    fn a_crash_leaves_no_core_dump() {
        disable_core_dumps();
        let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
        let core = limits
            .lines()
            .find(|l| l.starts_with("Max core file size"))
            .unwrap();
        let soft = core.split_whitespace().nth(4).unwrap();
        assert!(["0", "1"].contains(&soft), "{core}");
    }
}
