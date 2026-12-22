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
2. Make the change. Behavior must stay identical to PeerSim 1.0.5, including its quirks. [QUIRKS.md](docs/QUIRKS.md) lists the known ones.
3. For a behavior fix, add a configuration to `oracle/corpus/configs` that fails without it.
4. Run the full suite. It needs Docker, Bash, curl, unzip and shasum.

   ```sh
   conformance/verify.sh --jobs 6
   ```

5. Open a pull request. CI runs the same suite on Linux ARM64.

For performance changes, include results from `bench/run.sh` before and after.

## License

Contributions are licensed under [GPL v2](LICENSE), like the rest of the project.
