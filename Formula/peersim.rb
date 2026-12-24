class Peersim < Formula
  desc "Peer-to-peer network simulator that runs PeerSim configurations"
  homepage "https://github.com/nitinnat/peersim-rs"
  version "0.3.0"
  license "GPL-2.0-only"

  on_macos do
    on_arm do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.3.0/peersim-rs-v0.3.0-macos-aarch64.tar.gz"
      sha256 "87f7b61ee0554eb82a976c0c956acab867c69009eb7add3631cd23b99480bb63"
    end
    on_intel do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.3.0/peersim-rs-v0.3.0-macos-x86_64.tar.gz"
      sha256 "5ade3d91fecc47a5bc2cd29f6f971d9c669f9dd0f46a7958431ec6ba072226d6"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.3.0/peersim-rs-v0.3.0-linux-aarch64.tar.gz"
      sha256 "3fd2cc60767d3f3223322bb89349c88051c393ddc710d787e3ea594ad356d8c4"
    end
    on_intel do
      url "https://github.com/nitinnat/peersim-rs/releases/download/v0.3.0/peersim-rs-v0.3.0-linux-x86_64.tar.gz"
      sha256 "9b4e460b8fa9d4ad735120c451b233bab421ff88e20eaae249a11fe258e17b66"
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
