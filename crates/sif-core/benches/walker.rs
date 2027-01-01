use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use sif_core::reader::bench_walk_files;

const FILES: usize = 10_000;

struct Tree(PathBuf);

impl Tree {
    fn new(shape: &str, files_per_dir: usize, depth: usize) -> Self {
        let nonce = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let tree =
            Self(std::env::temp_dir().join(format!("sif-walker-{}-{nonce}", std::process::id())));
        fs::create_dir(&tree.0).unwrap();
        for start in (0..FILES).step_by(files_per_dir) {
            let mut leaf = tree.0.join(shape);
            if files_per_dir != FILES {
                leaf.push(format!("d{:04}", start / files_per_dir));
            }
            for level in 0..depth {
                leaf.push(format!("level-{level:02}"));
            }
            fs::create_dir_all(&leaf).unwrap();
            for i in start..(start + files_per_dir).min(FILES) {
                fs::write(leaf.join(format!("r{i:08}")), []).unwrap();
            }
        }
        tree
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn walker(c: &mut Criterion) {
    let mut group = c.benchmark_group("walker");
    group.throughput(Throughput::Elements(FILES as u64));
    for (shape, files_per_dir, depth) in [
        ("flat", FILES, 0),
        ("sharded", 1000, 0),
        ("wide", 10, 0),
        ("deep", 100, 32),
    ] {
        let tree = Tree::new(shape, files_per_dir, depth);
        let roots = [tree.0.join(shape).into_os_string().into_string().unwrap()];
        assert_eq!(bench_walk_files(&roots), FILES);
        group.bench_function(shape, |b| b.iter(|| black_box(bench_walk_files(&roots))));
    }
    group.finish();
}

criterion_group! {
    name = kernels;
    config = Criterion::default()
        .sample_size(15)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1));
    targets = walker
}
criterion_main!(kernels);
