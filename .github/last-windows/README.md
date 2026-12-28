# The feed of the last Windows app

There is no Windows app after v0.14.2. One that is installed asks for `latest.json` of the newest release, so every release carries this one, unchanged: the app then says that it is up to date, and does not give an error. One older than v0.14.2 is offered that version.

- `latest.json` is the file of [v0.14.2](https://github.com/SherinBloemendaal/eboekhouden-mcp/releases/tag/v0.14.2), byte for byte (`ci.yml` holds it to that). The app takes a setup only with the signature in it. That setup stands with v0.14.2, so that release has to stay.
- The Mac app does not read it: that one has `appcast.xml`, made anew for each release.
- It may go when nobody has the Windows app any more. Then take out this folder, the check in `ci.yml` and the three places in `release.yml` that name `latest.json` or `last-windows`.
