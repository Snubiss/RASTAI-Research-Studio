# fixtures/hf-server

A local fake of the Hugging Face Hub endpoints the node's downloader and the daemon's sign-in use (layout
rust-node-gateway-proto.md 7.9). The tests in `crates/rastai-node/tests/downloads.rs` and
`crates/rastai-server/tests/secrets.rs` include `fake_hub.rs` with `#[path]`, so it is test code and never part of the
node or the daemon.

| Endpoint | Answers |
|---|---|
| `GET /api/models/<repo>` and `GET /api/models/<repo>/revision/<revision>` | the commit and the file list (`siblings`), with `lfs.sha256` for an LFS file and `blobId` for a plain one; `main` and the commit are the known revisions, anything else is 404. `gated` is `false`, or `"manual"` for a gated repository; `cardData` holds `license` and `license_link` when the test set them (`set_license`) |
| `GET` or `HEAD /<repo>/resolve/<revision>/<file>` | the file's bytes (none for HEAD, with the same headers); `main` and the commit are the known revisions; a `Range: bytes=N-` gets 206 with the rest, or 200 with the whole file when the fake is set to ignore Range; past the end is 416 |
| `GET /api/whoami-v2` | `{"name": <user>}` for a bearer token the test added (`add_account`), else 401 |

What the fake can do, per file or per repository:

- **Drop a connection** after N body bytes, once (`drop_after`) or on every request (`drop_every_time`): the client sees
  a short body and retries.
- **Stall mid-file** (`stalls_at_drop`, with `drop_after`): the first answer sends that many bytes and then holds the
  connection open, so a test can kill or cancel the client while it is caught mid-file.
- **Ignore Range** (`ignores_range`): the client must start the partial file over.
- **List a wrong SHA-256** (`listed_sha256`): the client's hash check must refuse the file.
- **Gate a repository** (`gated`): 401 or 403 unless the request carries the granted bearer token. With `resolve_only`
  the listing answers 200 and only the file requests are gated, as the real Hub does for a gated repository.
- **Redirect a file** (`redirect`, one of `Redirect::None`, `ToCdn`, `NoLocation`, `LoopsToItself`, `PathToCommit`):
  `ToCdn` answers 302 to a second fake on its own port (built with `FakeHub::start_with_cdn`), which serves the same
  files under `/fake-cdn/`; the CDN fake records its own requests. `NoLocation` answers 302 with no Location header,
  and `LoopsToItself` answers 302 to the file's own address, so a client that follows redirects never ends.
  `PathToCommit` answers a request at `main` with a 302 whose Location is only a path, the same file at the
  repository's commit, before the gate is checked (as a renamed repository answers); at the commit the file answers
  itself, gate and all.
- **Send a wrong Content-Range** (`wrong_content_range`): a 206 whose range starts one byte late.
- **Answer every request with one status** (`answer_every_request_with`): a busy Hub (429), a broken one (5xx), or a
  302 with no Location, for whatever is asked.
- **Answer every request with a large body** (`answer_every_request_with_body_of`): a 200 whose body is that many
  bytes, for a client that must stop reading at its cap.

Every request is recorded (method, path, Range, Authorization), so a test can check what was asked for and what was not.
Names are plain ASCII: the fake does no percent-decoding. The fake listens on 127.0.0.1 only, so no test reaches the
network.
