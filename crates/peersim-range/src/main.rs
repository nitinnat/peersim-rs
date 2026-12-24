fn main() {
    let args = std::env::args().skip(1).collect();
    std::process::exit(peersim_range::sweep::run::<peersim_protocols::Library>(args));
}
