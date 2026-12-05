# Radarr 4.7.5.7809 fixture

`system_status.json` is derived, not recorded: a copy of the 5.28.0.10274
fixture with only the version strings changed. It stands for a Radarr older
than the adapter's minimum version (5.0.0.0), so the contract tests can
check that such a Radarr stays read-only.
