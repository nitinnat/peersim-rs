# Licensing

PeerSim Rust is licensed under GPL version 2 only. It ports PeerSim, whose
LGPL version 2 terms allow conversion to GPL version 2, and parts of it follow
OpenJDK (GPL version 2) and JEP (GPL). Every Cargo dependency offers a
compatible license.

Apache 2.0 remains a possible later license. The rest of this document records
where the code comes from and what that change would need.

The Python package in [`python`](../python) has a lock file of its own. It adds PyO3 and the
crates it needs, which offer MIT. The exceptions run only while PyO3 is built and are not part of
the package: `target-lexicon` (Apache 2.0 with the LLVM exception) and data in `unicode-ident`
(Unicode 3.0).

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
| OpenJDK collections | [`peersim-javacoll`](../crates/peersim-javacoll/src/lib.rs) describes a direct port of JDK bucket layout and tree bins. [`peersim_graph::jcoll`](../crates/peersim-graph/src/jcoll.rs) separately implements the same JDK iteration behavior. [OpenJDK HashMap](https://raw.githubusercontent.com/openjdk/jdk21u/master/src/java.base/share/classes/java/util/HashMap.java) carries GPLv2-only terms with the Classpath Exception. | The graph report's integer table now uses a Rust `BTreeMap`, and the generic table uses stable entry IDs. Both track enumeration separately from key/value storage and pass the existing Java vectors. The `HashMap` and `HashSet` tree-bin implementations still need review and replacement wherever they translate OpenJDK. |
| ARM64 floating point | [`peersim_javamath::trig`](../crates/peersim-javamath/src/trig.rs) is derived from the original [Netlib fdlibm](https://netlib.org/fdlibm/) sources and JDK outputs. The other routines also follow fdlibm. | Resolved. fdlibm permits redistribution with its [notices](../crates/peersim-javamath/NOTICE), which are recorded by source file. |
| PeerSim engine and components | The [implementation log](../IMPLEMENTATION_LOG.md) describes a source-informed port. The [kernel](../crates/peersim-kernel) and [graph](../crates/peersim-graph) packages, [engine](../crates/peersim-core/src/engine), [components](../crates/peersim-core/src/components), and [configuration tools](../crates/peersim-config) implement PeerSim or JEP behaviors. | Review at the file level for translated implementation code and distinguish it from independently implemented behavior. |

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

These changes restructure code that was written with the original source in
view. They keep behavior and improve the code, but they do not by themselves
make it independent of PeerSim, OpenJDK or JEP. An Apache 2.0 release still
needs permission from the PeerSim rights holders, or a rewrite from a
behavioral specification by authors who have not seen the source. OpenJDK and
JEP derived code needs the same treatment separately.

### ARM64 trig

`Math.sin` and `Math.cos` were rebuilt from the Netlib C files, using JDK 21 on
ARM64 only as a black box to choose fused operations, groupings and
thresholds. The author of the replacement did not consult HotSpot source or
the previous implementation. The final version matched the JDK bit for bit on
313.8 million inputs per function, covering reduced, medium and large
arguments, neighborhoods of multiples of pi/4, exponent boundaries and NaN
payloads. The JDK gave the same vectors in interpreter, C1, C2 and `-Xcomp`
modes. The unused `StrictMath` sine and cosine were removed.

Off-the-shelf alternatives do not work: plain fdlibm and Rust `libm` 0.2.16
each differ from the JDK on millions of 80 million tested inputs.
