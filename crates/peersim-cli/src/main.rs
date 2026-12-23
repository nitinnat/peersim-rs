fn main() {
    let args = std::env::args().skip(1).collect();
    std::process::exit(peersim_core::cli::run::<peersim_core::cli::Stock>(args));
}
