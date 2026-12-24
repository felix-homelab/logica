# Changelog

What changes for the people who use Logica, its MCP server or its command line. The format
follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). How entries are written is in
[RELEASING.md](RELEASING.md#changelog).

## [Unreleased]

### Added

- **The DLA's firmware has a version of its own, 0.1.0 at its first release.** An analyser with
  Logica's firmware says "Logica 0.1.0" whatever the app's version is. Analysers from the bench
  still say 0.2.0, which does not make them newer. (#284)

- **Logica's firmware switches the outputs off when the computer goes away,** and sets the
  analyser's status light: ready, on USB 2 or fault. Outputs go off when the connection or the
  program is gone for 5 s, and before a restart. Only for a capture design that takes these
  settings. Tested on the computer; not run on a device. (#283)
