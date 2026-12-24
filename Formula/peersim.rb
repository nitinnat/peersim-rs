class Peersim < Formula
  desc "Peer-to-peer network simulator that runs PeerSim configurations"
  homepage "https://github.com/nitinnat/peersim-rs"
  # Release 0.2.0 has no binaries for macOS. Later formulas come from packaging/formula.sh.
  url "https://github.com/nitinnat/peersim-rs/archive/refs/tags/v0.2.0.tar.gz"
  sha256 "a9f05f631f6e016fd784c023663def245efe157055f5308aeda2e93f04989b24"
  license "GPL-2.0-only"

  on_macos do
    depends_on "rust" => :build
  end

  on_linux do
    on_arm do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.2.0/peersim-rs-v0.2.0-linux-aarch64.tar.gz"
      sha256 "62745c9e48fce27a096355c963db6bcfa64b33e382c9ac4c46cfeffd00e559d7"
    end
    on_intel do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.2.0/peersim-rs-v0.2.0-linux-x86_64.tar.gz"
      sha256 "e7805f5317704239c4525a0f34280a279f3da0ab66cb21356b4c8cc7a117447c"
    end
  end

  def install
    if OS.mac?
      %w[cli range trace].each { |crate| system "cargo", "install", *std_cargo_args(path: "crates/peersim-#{crate}") }
    else
      bin.install "peersim", "rangesim", "checkconfig", "tracediff"
      pkgshare.install "licenses"
    end
  end

  test do
    (testpath/"config.txt").write <<~CONFIG
      random.seed 1
      simulation.cycles 2
      network.size 10
      protocol.lnk IdleProtocol
      protocol.avg example.aggregation.AverageFunction
      protocol.avg.linkable lnk
      init.rnd WireKOut
      init.rnd.protocol lnk
      init.rnd.k 3
      init.lin LinearDistribution
      init.lin.protocol avg
      init.lin.max 10
      init.lin.min 1
      control.obs example.aggregation.AverageObserver
      control.obs.protocol avg
    CONFIG
    assert_match "control.obs: 0 1.0 10.0 10 5.5", shell_output("#{bin}/peersim config.txt")
    assert_match "control.obs", shell_output("#{bin}/checkconfig config.txt")
    system bin/"rangesim", "config.txt", "range.a=network.size;8,10"
    system bin/"peersim", "--trace-out", "a.trace", "config.txt"
    system bin/"tracediff", "a.trace", "a.trace"
  end
end
