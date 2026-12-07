//! Parallel directory reads for a resolver walk.
//!
//! A package build walks every installed package under its type roots, and
//! nearly all of that time is `read_dir` and realpath syscalls that do not
//! depend on one another. The walk itself stays sequential, since its
//! partition and path order is the output, so the reads are fetched ahead of
//! it in parallel.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use rotor_support::gopath;

use crate::resolver::{ROJO_DEFAULT_NAME, realpath_or};

/// What a directory entry is, decided without following links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
	/// A directory (not a link to one).
	Dir,
	/// A regular file.
	File,
	/// A symlink, junction, or anything else that needs a following `stat`.
	Other,
}

/// One entry of a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
	/// The entry's file name.
	pub name: String,
	/// What the directory scan said the entry is.
	pub kind: EntryKind,
}

/// `os.ReadDir`: the entries of `path` sorted by file name.
pub fn read_dir(path: &str) -> io::Result<Vec<Entry>> {
	let mut entries = Vec::new();
	for entry in fs::read_dir(path)? {
		let entry = entry?;
		let file_type = entry.file_type()?;
		let kind = if file_type.is_dir() {
			EntryKind::Dir
		} else if file_type.is_file() {
			EntryKind::File
		} else {
			EntryKind::Other
		};
		entries.push(Entry {
			name: entry.file_name().to_string_lossy().into_owned(),
			kind,
		});
	}
	entries.sort_by(|a, b| a.name.cmp(&b.name));
	Ok(entries)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The directory reads one resolver walk will make, fetched ahead of it in
/// parallel.
#[derive(Default)]
pub struct DirectoryListings {
	/// Physical directory to its listing; `None` records a failed read.
	entries: Mutex<HashMap<String, Option<Arc<[Entry]>>>>,
	/// Logical link path to its physical path.
	realpaths: Mutex<HashMap<String, String>>,
}

/// Reads the tree under `root` the way the walk's directory search will:
/// every directory down to the first one holding a `default.project.json`,
/// following links to directories.
#[must_use]
pub fn prefetch_directory_listings(root: &str) -> DirectoryListings {
	let listings = DirectoryListings::default();
	let first = realpath_or(root);
	let mut visited = HashSet::new();
	visited.insert(first.clone());
	let mut initial = VecDeque::new();
	visit_one(&first, &listings, &mut visited, &mut initial);
	if initial.is_empty() {
		return listings;
	}
	if initial.len() == 1 {
		while let Some(next) = initial.pop_front() {
			visit_one(&next, &listings, &mut visited, &mut initial);
		}
		return listings;
	}
	let worker_count = std::thread::available_parallelism()
		.map_or(1, std::num::NonZero::get)
		.min(4)
		.min(initial.len());
	let state = Mutex::new(WalkState {
		queue: initial,
		visited,
		active: 0,
	});
	let wake = Condvar::new();
	std::thread::scope(|scope| {
		for _ in 1..worker_count {
			scope.spawn(|| walk_worker(&listings, &state, &wake));
		}
		walk_worker(&listings, &state, &wake);
	});
	listings
}

struct WalkState {
	queue: VecDeque<String>,
	visited: HashSet<String>,
	active: usize,
}

/// Decrements `active` and wakes sleeping peers if `scan` unwinds before reporting completion.
struct ActiveGuard<'a> {
	state: &'a Mutex<WalkState>,
	wake: &'a Condvar,
	disarmed: bool,
}

impl Drop for ActiveGuard<'_> {
	fn drop(&mut self) {
		if self.disarmed {
			return;
		}
		let mut guard = locked(self.state);
		guard.active -= 1;
		drop(guard);
		self.wake.notify_all();
	}
}

fn walk_worker(listings: &DirectoryListings, state: &Mutex<WalkState>, wake: &Condvar) {
	walk_worker_with(state, wake, &|physical| scan_dir(physical, listings));
}

fn walk_worker_with(state: &Mutex<WalkState>, wake: &Condvar, scan: &(dyn Fn(&str) -> Vec<String> + Sync)) {
	loop {
		let (physical, mut active) = {
			let mut guard = locked(state);
			loop {
				if let Some(next) = guard.queue.pop_front() {
					guard.active += 1;
					break (
						next,
						ActiveGuard {
							state,
							wake,
							disarmed: false,
						},
					);
				}
				if guard.active == 0 {
					return;
				}
				guard = wake.wait(guard).unwrap_or_else(PoisonError::into_inner);
			}
		};
		let discovered = scan(&physical);
		let mut guard = locked(state);
		guard.active -= 1;
		active.disarmed = true;
		for next in discovered {
			if guard.visited.insert(next.clone()) {
				guard.queue.push_back(next);
			}
		}
		drop(guard);
		wake.notify_all();
	}
}

fn visit_one(
	physical: &str,
	listings: &DirectoryListings,
	visited: &mut HashSet<String>,
	queue: &mut VecDeque<String>,
) {
	for next in scan_dir(physical, listings) {
		if visited.insert(next.clone()) {
			queue.push_back(next);
		}
	}
}

fn scan_dir(physical: &str, listings: &DirectoryListings) -> Vec<String> {
	let entries = read_dir(physical).ok().map(Arc::<[Entry]>::from);
	locked(&listings.entries).insert(physical.to_owned(), entries.clone());
	let Some(entries) = entries else {
		return Vec::new();
	};
	if entries.iter().any(|entry| entry.name == ROJO_DEFAULT_NAME) {
		return Vec::new();
	}
	let mut next = Vec::new();
	let mut links = Vec::new();
	for entry in entries.iter() {
		match entry.kind {
			EntryKind::Dir => next.push(gopath::join(&[physical, &entry.name])),
			EntryKind::File => {}
			EntryKind::Other => links.push(entry),
		}
	}
	for entry in links {
		let child = gopath::join(&[physical, &entry.name]);
		if !fs::metadata(&child).is_ok_and(|info| info.is_dir()) {
			continue;
		}
		let real = realpath_or(&child);
		locked(&listings.realpaths).insert(child, real.clone());
		next.push(real);
	}
	next
}

impl DirectoryListings {
	/// The listing of `physical`, from the prefetch when it covered it.
	pub fn read_dir(&self, physical: &str) -> Option<Arc<[Entry]>> {
		if let Some(cached) = locked(&self.entries).get(physical) {
			return cached.clone();
		}
		read_dir(physical).ok().map(Arc::<[Entry]>::from)
	}

	/// Answers for a link the prefetch followed. The prefetch only saw links
	/// under physical directories, so the logical path has to match one.
	pub fn realpath(&self, path: &str) -> String {
		if let Some(real) = locked(&self.realpaths).get(path) {
			return real.clone();
		}
		realpath_or(path)
	}
}

#[cfg(test)]
mod tests {
	use std::collections::{HashSet, VecDeque};
	use std::sync::{Condvar, Mutex, mpsc};
	use std::time::Duration;

	use super::{WalkState, walk_worker_with};

	#[test]
	fn walk_worker_wakes_peers_on_panic() {
		let (started, started_rx) = mpsc::channel();
		let (release, release_rx) = mpsc::channel::<()>();
		let release_rx = Mutex::new(release_rx);
		let (done_tx, done_rx) = mpsc::channel();
		let runner = std::thread::spawn(move || {
			let state = Mutex::new(WalkState {
				queue: VecDeque::from(["root".to_owned()]),
				visited: HashSet::from(["root".to_owned()]),
				active: 0,
			});
			let wake = Condvar::new();
			std::thread::scope(|scope| {
				let panicking = scope.spawn(|| {
					walk_worker_with(&state, &wake, &|_| {
						let _ = started.send(());
						let _ = super::locked(&release_rx).recv_timeout(Duration::from_secs(2));
						panic!("scan panicked");
					});
				});
				started_rx
					.recv_timeout(Duration::from_secs(2))
					.expect("first worker started");
				let peer = scope.spawn(|| walk_worker_with(&state, &wake, &|_| Vec::new()));
				std::thread::sleep(Duration::from_millis(50));
				drop(release);
				peer.join().expect("peer worker should finish cleanly");
				assert!(panicking.join().is_err(), "panicking worker should return Err");
			});
			let _ = done_tx.send(());
		});
		done_rx
			.recv_timeout(Duration::from_secs(2))
			.expect("walk_worker deadlocked waiting on panicked peer");
		runner.join().expect("runner thread");
	}
}
