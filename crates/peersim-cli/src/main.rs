fn main() {
    let args = std::env::args().skip(1).collect();
    std::process::exit(pscore::cli::run::<pscore::cli::Stock>(args));
}
