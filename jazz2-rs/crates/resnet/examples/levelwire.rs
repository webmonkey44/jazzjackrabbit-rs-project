//! levelwire to|from IN OUT: converts a level between the cache layout and the 3.9.0 wire layout
fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 4 {
        eprintln!("usage: levelwire to|from IN OUT");
        std::process::exit(2);
    }
    let data = std::fs::read(&a[2]).expect("input");
    let out = match a[1].as_str() {
        "to" => resnet::level_wire::to_wire(&data),
        "from" => resnet::level_wire::from_wire(&data),
        _ => None,
    };
    match out {
        Some(o) => std::fs::write(&a[3], o).expect("output"),
        None => {
            eprintln!("not a level this can convert");
            std::process::exit(1);
        }
    }
}
