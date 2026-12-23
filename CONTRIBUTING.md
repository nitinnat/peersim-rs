# Contributing

Bug reports, fixes and new test configurations are welcome.

## Reporting a difference from Java PeerSim

[Open an issue](https://github.com/nitinnat/peersim-rs/issues) with:

- the configuration file and random seed
- the command you ran and your platform
- the first line of output that differs

`conformance/run.sh --explain <case>` shows the first difference for a corpus case.

## Making a change

1. Branch from `main`.
2. Make the change. With `PEERSIM_COMPAT=1.0.5`, behavior must stay identical to PeerSim 1.0.5, including its [quirks](docs/QUIRKS.md). Fixes for PeerSim bugs apply only outside that mode.
3. For a difference from PeerSim, add a configuration to `oracle/corpus/configs` that fails without your change. For a PeerSim bug, add a test to `crates/peersim-core/tests/fixes.rs` that shows both behaviors.
4. Run the full suite. It needs Docker, Bash, curl, unzip and shasum.

   ```sh
   conformance/verify.sh --jobs 6
   ```

5. Open a pull request. CI runs the same suite on Linux ARM64.

For performance changes, include results from `bench/run.sh` before and after.

## License

Contributions are licensed under [GPL v2](LICENSE), like the rest of the project.
