# Sonarr 4.0.2.1183 fixture

`system_status.json` is derived, not recorded: a copy of the 4.0.20.3014
fixture with only the version strings changed. It stands for a Sonarr older
than the adapter's minimum version (4.0.4.0, the first release with
`addOptions.monitor: "skip"`), so the contract tests can check that such a
Sonarr stays read-only.
