class Peersim < Formula
  desc "Peer-to-peer network simulator that runs PeerSim configurations"
  homepage "https://github.com/nitinnat/peersim-rs"
  version "0.4.0"
  license "GPL-2.0-only"

  on_macos do
    on_arm do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.4.0/peersim-rs-v0.4.0-macos-aarch64.tar.gz"
      sha256 "47b1d8061e13e1ad2ddd652ed1174c721499c52be63963370f0f2604210bb55a"
    end
    on_intel do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.4.0/peersim-rs-v0.4.0-macos-x86_64.tar.gz"
      sha256 "e5c3aa5307fa3830460fa834d7d94749c70bd5ca7f5da5fc1d91e5cdfa4b70e7"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.4.0/peersim-rs-v0.4.0-linux-aarch64.tar.gz"
      sha256 "14c856125821ab619dbc325d06b4cc2882abe7908bdc1066a3de0652a6072e52"
    end
    on_intel do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.4.0/peersim-rs-v0.4.0-linux-x86_64.tar.gz"
      sha256 "a13dc721473600b89fef283912540b3a050931e4dbf56b2f55c62c54e521d8fb"
    end
  end

  def install
    bin.install "peersim", "peersim-plot", "rangesim", "checkconfig", "tracediff"
    pkgshare.install "licenses"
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
