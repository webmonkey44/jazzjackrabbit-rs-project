//! pakcmp SOURCE_DIR OUT_CACHE [REFERENCE.pak]: builds OUT_CACHE/Source.pak from SOURCE_DIR and, given a
//! reference pak (the C++ one), compares every file in it
use jazz2_core::content::{import::anims, pak::Pak};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = std::time::Instant::now();
    let n = anims::convert_source_assets(Path::new(&a[1]), Path::new(&a[2]), &mut |l| eprintln!("{l}")).expect("convert");
    eprintln!("{n} files in {:?}", t.elapsed());
    let Some(r) = a.get(3) else { return };
    let mine = Pak::open(&Path::new(&a[2]).join("Source.pak")).expect("open mine");
    let refp = Pak::open(Path::new(r)).expect("open ref");
    println!("mine {} files, reference {} files", mine.file_count(), refp.file_count());
    let (mut same, mut diff) = (0, 0);
    for p in mine.paths() {
        match refp.read(&p) {
            None => println!("only mine: {p}"),
            Some(x) => {
                let x = x.unwrap();
                let m = mine.read(&p).unwrap().unwrap();
                if m == x {
                    same += 1;
                } else {
                    diff += 1;
                    println!("differ: {p} ({} vs {} bytes)", m.len(), x.len());
                }
            }
        }
    }
    println!("same {same}, differ {diff}");
}
