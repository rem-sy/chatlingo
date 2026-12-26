# Windows releases

Start a candidate on a branch named `release/vX.Y.Z`. Match the branch version in the npm and Cargo manifests and lockfiles and in `src-tauri/tauri.conf.json`. Update `release-notes.md` before validating. Commit fixes to the same candidate branch at the same version if validation fails.

The Release workflow validates each candidate on a disposable Windows Server 2022 runner. It verifies the previous public installer, builds and signs the candidate, upgrades the installed app, and runs browser and native smoke tests. The runner uses disposable profiles and synthetic screenshot fixtures. It then downloads the uploaded workflow artifact and verifies the four files against the hashes recorded before upload.

Tag the exact successful candidate commit once. The tag workflow checks that commit's successful validation run and uses its signed artifact. It checks all four GitHub draft assets against the recorded sizes and hashes before publishing them. The public updater manifest and installer signature can then be checked at the latest release endpoint. Advance `main` to the published commit after that check, using a fast-forward. If publication fails after tagging, keep the tag and rerun publication after diagnosing the failure.

## Previous attempts

- `v1.3.3` built and signed successfully. The release job failed before upload because its verifier looked for a Cargo intermediate directory that the runner did not have.
- `v1.3.4` verified the updater signature and installed the upgrade. The hosted `windows-latest` WebView2 process omitted the requested debugging port, so the job could not run the native smoke harness. The public `v1.3.2` build reproduced that behavior. The same native startup probe passed on `windows-2022`.
- `v1.3.5` was cancelled before release assets were uploaded when the release scope changed to `v1.4.0`.

The earlier attempt tags remain in Git. The GitHub Releases page and public updater manifest determine which versions reached users.
