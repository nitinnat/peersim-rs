fn main() {
    let args = std::env::args().skip(1).collect();
    std::process::exit(psrange::sweep::run::<pscore::cli::Stock>(args));
}
