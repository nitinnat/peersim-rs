# Apache 2.0 release audit

Apache 2.0 is the intended license. The Rust workspace still needs a source
provenance review before the repository can make that grant.

## Java reference

`oracle/prepare.sh` downloads the official PeerSim 1.0.5 archive and checks its
SHA-256 before extraction. The three jars from that archive are byte-for-byte
identical to the previously tracked jars. The reference is an ignored local
test input under `oracle/vendor/`. The Rust build has no dependency on the
reference distribution.

The Java source in the reference archive carries GNU LGPL version 2 notices.
PeerSim's distribution README describes the bundled JEP library as GPL. The
upstream terms still apply to the downloaded artifacts. Earlier commits
include the reference files. Removing them from the current tree leaves those
commits intact.

## Rust workspace

| Area | Evidence | Release status |
| --- | --- | --- |
| Cargo dependencies | The 20 registry packages in `cargo metadata --locked` declare Apache 2.0, MIT, 0BSD or Zlib options. | Retain the applicable third-party notices when distributing. |
| OpenJDK collections | [`javacoll`](../crates/javacoll/src/lib.rs) describes a direct port of JDK bucket layout and tree bins. [`psgraph::jcoll`](../crates/psgraph/src/jcoll.rs) separately implements the same JDK iteration behavior. [OpenJDK HashMap](https://raw.githubusercontent.com/openjdk/jdk21u/master/src/java.base/share/classes/java/util/HashMap.java) carries GPLv2-only terms with the Classpath Exception. | The graph report's integer table now uses a Rust `BTreeMap`, and the generic table uses stable entry IDs. Both track enumeration separately from key/value storage and pass the existing Java vectors. The `HashMap` and `HashSet` tree-bin implementations still need review and replacement wherever they translate OpenJDK. |
| ARM64 floating point | [`javamath::trig`](../crates/javamath/src/trig.rs) identifies the [OpenJDK HotSpot trig stub](https://raw.githubusercontent.com/openjdk/jdk21u/master/src/hotspot/cpu/aarch64/macroAssembler_aarch64_trig.cpp), which carries GPLv2-only terms. Other routines reference [original fdlibm](https://netlib.org/fdlibm/e_pow.c), which permits redistribution with its notice preserved. | [The original fdlibm notices](../crates/javamath/NOTICE) are recorded by source file. The HotSpot-specific code still needs separate provenance review and a replacement for derived code. |
| PeerSim engine and components | The [implementation log](../IMPLEMENTATION_LOG.md) describes a source-informed port. The [kernel](../crates/pskernel) and [graph](../crates/psgraph) packages, [engine](../crates/pscore/src/engine), [components](../crates/pscore/src/components), and [configuration tools](../crates/psconfig) implement PeerSim or JEP behaviors. | Review at the file level for translated implementation code and distinguish it from independently implemented behavior. |

Use the existing Java-generated collection, math, config, kernel and graph
vectors and the ARM64 conformance suite to verify independently sourced
replacements. Keep the original test corpus and expected outputs in those
comparisons.

## Replacement evidence

The graph package now uses the shared collection implementation. Its
Java-generated vectors still check internal hash-set tree shape and output
order. Tree rotation and successor removal use the public-domain JSR-166
[TreeBin routines](https://android.googlesource.com/platform/libcore/+/b8b75116273ecfdb8ffdd1869b1c0dd04570a95e/luni/src/main/java/java/util/concurrent/ConcurrentHashMap.java)
as the source basis. The JDK-specific bucket-order and tree-transition code
still needs review.

The event queue uses a zero-based Rust vector of key/payload pairs. Weighted
permutation stores each weight with its element index. Existing kernel vectors
check tie order, packed keys, random draws, and permutation output. The engine
uses an explicit cycle-loop exit and calculates positive event logging
intervals directly. The Newscast merge builds a filtered stream of neighbor
candidates, and regular randomized cycles track their scheduling window.

### ARM64 trig experiments

In Linux ARM64 Docker, both candidate native Rust backends passed all 165
simulator cases and the Inet integration check. Both failed the JDK 21 ARM64
math vectors. Across 80 million inputs per function, fdlibm differed on
1,547,407 sine outputs and 6,501,333 cosine outputs. Rust libm 0.2.16
differed on 1,772,314 sine outputs and 6,741,600 cosine outputs.
The production trig backend remains in place.

JDK 21 Math specifies an error bound rather than correctly rounded results.
The following cases were queried directly on ARM64 Temurin 21.0.13.1. The
nearest results were calculated independently with decimal Taylor series.

| Function | Input bits | Java output bits | Nearest binary64 |
| --- | --- | --- | --- |
| Sine | `3fe09f12b1fa67b3` | `3fdfc49beb74d2bd` | `3fdfc49beb74d2bc` |
| Cosine | `c04921f470fa8bd6` | `3feffffff423b032` | `3feffffff423b033` |

The independently derived replacement needs the Netlib coefficients and
polynomials and the ARM64 JDK as a black-box oracle. Compare fused rounding
and grouping on reduced inputs first, then cover near-multiples of π/2,
range boundaries, large inputs, and raw NaN results. Validate with the
existing literal and digest vectors and the complete simulator suite.
