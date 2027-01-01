# CircleCI update packages

The RoveBrowser CircleCI project runs `package-updates` on `main` for Canary
and on matching `v*` release tags for Preview. It uses the existing installer
and Linux packaging scripts, and stores only the installer, portable archives
and manifest under `rove/` in the two packaging jobs.

Each manifest identifies the exact commit, release ref, version and platform,
and records the SHA-256 and byte length of each expected file. Preview tags must
match the version in `package.json`; CircleCI job numbers must not be compared
to the GitLab Canary pipeline sequence.

These job artifacts are not a public update feed. Keep CircleCI credentials
out of the repository, binaries, URLs and release inputs given to the client.
If anonymous download is not available, a publication step must fetch the
artifacts with a server-side secret and publish the reviewed packages and
manifest to a trusted public host. Before offering the source in Settings,
verify one successful pipeline, the exact commit/tag, and a download with no
token or signed-in browser. Linux artifacts are currently for manual install;
they do not provide Linux in-app Canary updates until a CircleCI feed is added.
