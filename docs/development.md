# Development

## Setup

You need Rust, Node 24, a Docker daemon reachable through its socket, and `cargo quoll`, at the tag of the quoll the
contract uses:

```bash
git clone https://github.com/4thlabs/hangar.git && cd hangar
cargo install --git https://github.com/4thlabs/quoll --tag v0.17.0 quoll-cli --locked
npm ci                 # the repository's tooling: Prettier and ESLint
npm ci --prefix web    # the page
cp .env.example .env
cargo quoll dev
```

The page is served at <http://localhost:5173>. With the example `.env`, everything Hangar writes, the store clone,
the installed links, `.env.global` and its notifications, goes to `./.data`, which is git-ignored.

## Scripts

| Command                                 | What it does                                                              |
| --------------------------------------- | ------------------------------------------------------------------------- |
| `cargo quoll dev`                       | The server, orval and Vite, each run again as its sources change          |
| `cargo quoll build`                     | The OpenAPI document, orval's TypeScript, then `tsc` and Vite's build     |
| `cargo test --workspace --all-features` | The Rust tests                                                            |
| `npm test --prefix web`                 | The page's tests, Vitest once                                             |
| `npm run lint --prefix web`             | oxlint's type-aware rules on the page, once orval's TypeScript is written |
| `npm run lint`                          | ESLint on `web/src`, warnings as errors                                   |
| `npm run format` / `format:check`       | Prettier, on the whole repository                                         |
| `cargo run -p hangar-cli -- <args>`     | The `hangar` binary                                                       |

CI runs on every pull request and push to `main`. Its `ci` job runs `format:check` and `lint`, its `rust` job checks
the Cargo workspace, and its `web` job builds, lints and tests the page (see the Rust section of
[`AGENTS.md`](../AGENTS.md)). Its `cli` job builds the static `hangar` binary for the host, and `image-check` builds
the image. Each push to `main` (a merged pull request) and each `v*` tag also builds the image for `amd64` and `arm64`
and publishes it to `ghcr.io/4thlabs/hangar`, once the `ci`, `rust`, `web` and `image-check` jobs pass: as `edge` for
`main`, as the release tags for a `v*` tag.

A release is cut with `gh release create vX.Y.Z --notes "…"`, which pushes the tag. The `v*` tag
then attaches the binaries of the `cli` job to its release, with their checksums
(`hangar-x86_64-unknown-linux-musl`, `hangar-aarch64-unknown-linux-musl`, and each one's `.sha256`).
A tag pushed alone, with `git push`, gets a release without notes, which `gh release edit vX.Y.Z
--notes "…"` fills in.

## The server

The server is in Rust, in the Cargo workspace (see the Rust section of [`AGENTS.md`](../AGENTS.md)). Its page is in
`web/`, in English only. `cargo quoll dev` writes the OpenAPI document and orval's hooks, starts the server, then Vite,
which serves the page at <http://localhost:5173> and proxies `/api` to the server. A change to a crate rebuilds and
restarts the server, a change to the contract writes the hooks again. The server listens on 127.0.0.1:3011, the `HOST`
and `PORT` that the `env` of `[[workspace.metadata.quoll.server]]` gives it, beside its `url` and the proxy's target, so
that it runs beside a Hangar container on 3010.

`npm run lint --prefix web` runs oxlint's type-aware rules on the page, once `cargo quoll gen` has written orval's
TypeScript. The page's coding rules, and what each linter checks, are in
[`docs/web/CODING_RULES.md`](web/CODING_RULES.md).

`cargo quoll build` builds the page in `web/dist`, which the server serves when `HANGAR_PAGE_DIR` names it:
`HANGAR_PAGE_DIR=web/dist cargo run -p hangar-server`, at <http://localhost:3010>.

The server reads its settings from the environment, then from the `.env` of the directory it runs in, as the
`hangar` binary does; an empty variable is not set. A value missing or bad stops it at the start, with every variable
at fault named. `HANGAR_SECRET`, `HANGAR_OIDC_CLIENT_SECRET`, `GITHUB_TOKEN` and `FINNHUB_API_KEY` may each come
from the file their `_FILE` names instead, read once by `Environment::variable_or_file` at the start.

| Variable                                                | What it is                                                   |
| ------------------------------------------------------- | ------------------------------------------------------------ |
| `HOST`, `PORT`                                          | Where it listens, an IP and a port; `0.0.0.0:3010` unset     |
| `HANGAR_DATA_DIR`                                       | The data directory, required                                 |
| `HANGAR_STORE_URL`                                      | The git URL of the store, required                           |
| `DOMAIN`                                                | The domain the apps are served under, required               |
| `GITHUB_TOKEN`, `FINNHUB_API_KEY`                       | The keys of the widgets that call those services             |
| `HANGAR_SSH_HOST`, `HANGAR_SSH_USER`, `HANGAR_SSH_PORT` | The host the terminal signs in to; a port 1–65535            |
| `HANGAR_PAGE_DIR`                                       | The page to serve beside the API, with its `index.html`      |
| `HANGAR_URL`                                            | The origin the page is reached at, no path, required         |
| `HANGAR_SECRET`                                         | What the cookies are signed with, 32 bytes or more, required |
| `HANGAR_OIDC_ISSUER`, `HANGAR_OIDC_CLIENT_ID`           | The identity provider, set together                          |
| `HANGAR_OIDC_CLIENT_SECRET`                             | The client's secret, unset for a public client               |
| `HANGAR_OIDC_REDIRECT_URL`                              | The callback; `<HANGAR_URL>/api/auth/oidc/callback` unset    |
| `<NAME>_PASSWORD_HASH`                                  | A user's password hash, unless `hangar.yml` gives one        |
| `<NAME>_PASSWORD_HASH_FILE`                             | The file of that hash, read once at the start, not with both |
| `<NAME>_TOKEN_HASH`                                     | A user's token hash, unless `hangar.yml` gives one           |
| `<NAME>_TOKEN_HASH_FILE`                                | The file of that hash, read once at the start, not with both |
| `<VARIABLE>_FILE`                                       | The file of a secret above, read at the start, not with both |

### Signing in

The users of `hangar.yml` sign in (see [the store](store.md#users)), by password or through an OpenID Connect provider,
and every route but those of `/api/auth` and `/api/health` answers 401 without a session or a user's token as
`Authorization: Bearer`. The session is a cookie the server signs with a key derived from `HANGAR_SECRET`,
`openssl rand -base64 32` prints one: it holds the user's email, when they signed in, its expiry, and a value of their
credentials, and nothing is kept on the server. A session lasts seven days, and is renewed once a day old while the page
is open, but never past thirty days from the sign-in. Signing out clears the cookie; a user removed from `hangar.yml`,
or whose password's hash or `oidcSubject` changed, is signed out once Hangar reads the file again; changing
`HANGAR_SECRET` signs everyone out.

The cookies are `HttpOnly` and `SameSite=Lax`. When `HANGAR_URL` is `https`, they are `Secure` too, with the prefix
`__Host-` (`__Host-hangar-session`), which a page of a subdomain, as the apps Hangar serves, cannot set. Over plain
HTTP, a LAN address or `http://localhost` under `cargo quoll dev`, a browser keeps neither, Safari on `localhost`
included: they are `hangar-session` and `hangar-oidc`, neither `Secure` nor `__Host-`, and anyone on the network can
read them. **Plain HTTP is for a trusted network only**: anywhere else, serve Hangar over HTTPS. A `POST` or any other
request that changes something is refused with a 403 from another origin than `HANGAR_URL`'s. Under `cargo quoll dev`,
the page's origin is Vite's:

```bash
HANGAR_URL=http://localhost:5173
```

`HANGAR_URL` is an origin, `https://hangar.example.com`, with no path: the page is served at the root of its host.

Ten sign-ins by password for one email in fifteen minutes that did not succeed refuse that email with a 429 until the
oldest is fifteen minutes old, which its `Retry-After` says in seconds, and the page in minutes. An attempt is counted
as it starts, so that requests sent at once cannot get past the limit, and forgotten with the others of its email once
one succeeds. The limit is per email: behind the reverse proxy every request comes from its address. The users
`hangar.yml` lists are counted apart from the emails it does not, which are bounded: guesses on unknown emails never
refuse a user. The routes of `/api/auth` read a body of 16 KiB at most.

For the identity provider, register a confidential client whose redirect URL is the callback,
`<HANGAR_URL>/api/auth/oidc/callback`, and give the server its issuer, as the provider writes it in its discovery
document, its client id and its secret. The sign-in asks for the scopes `openid`, `email` and `profile`, with PKCE,
and checks the ID token against the provider's keys. The provider's discovery document and keys are kept five minutes,
one discovery at a time and 10 s at most, and discovered anew when they refuse an ID token's signature, as after the
provider rotated its keys, unless they are less than 30 s old. Under `cargo quoll dev`, the callback goes through Vite
too: `http://localhost:5173/api/auth/oidc/callback`.

### The store

The store's routes run on the core's `Store`. **Store → Install**
links an app into `app-installed/` and seeds the variables its files reference; **Uninstall** runs `docker compose down`
first, and removes the link once compose has taken the app down: an app compose does not take down stays installed, so
that compose still reaches its files. Its folder in the store and its volumes are kept. An app installed that the store
no longer reads, its folder gone or its `compose.yml` or `hangar.yml` broken, goes by its link: compose takes down what
it can read of it, and the link is removed all the same. `/store` filters by installed or not on the server, which
counts both, and narrows by the name the navbar's search field puts in `?q=`; an invalid `hangar.yml` is shown there
with its field at fault.

**Store → New app** opens the template of a `compose.yml`, and saves it under the id typed in once `docker compose
config` accepts it: a file refused creates nothing, not even the app's folder. Each card's pencil opens the app's
editor, `/store/<app>/edit`, on its `compose.yml`: its files in a tree, 5 folders deep and 500 files at most, with no
hidden file, symlink, binary, or file over 1 MiB, the most a save writes too; a draft per file opened, and why a save was refused under the editor.
Leaving the editor while a file is unsaved asks first, naming the files: Stay keeps the drafts, Discard and leave goes.
It is TanStack Router's `useBlocker`, set only while a file is unsaved, and its `beforeunload` handler makes the browser
ask before a reload or a closed tab. Signing out asks first, through `mayLeave` (`modules/common/helpers/may-leave.ts`),
which runs the router's blockers as a navigation to `/login` would: on Stay nothing is sent and the user stays signed
in. Then the logout runs where the page is. Once it answered, `Session.forgetUser()` drops what the user read by one
rule, not by who observes it: the session first, every read but the sign-in's options, and every mutation. Only then
does the page go to `/login`, without asking again. A logout answered 401 found the session expired, which is signed out
too: its `meta.signsOut` keeps the client from taking that 401 for a session lost. A logout that fails otherwise shows a
toast that says why, and the page stays as it is, its drafts kept. The guard holds one navigation at a time: a new one
answers the one held as Stay, as does the editor going away while it asks. The dialog names the files unsaved when it
asked; a save that ends while it asks, leaving nothing unsaved, lets the navigation go. A session found expired, a 401
of any other call, goes to `/login` through the router, which the editor asks about too, and once there `forgetUser`'s
rule drops what the user read.
Under the tree, the app's services as Docker runs them, from `GET /api/docker/apps/<app>`, read again as the page's
follow stream says the containers changed, and at once after a save that changed a compose file: each one unfolds into
its containers, their state, CPU, memory and logs. An app with no
container says it is not started; one that is not installed, the 404 `docker.unknown_project`, says so; any other failure
says why, with a Retry. Each service's line of `compose.yml` ends with its status and its count of containers running,
their CPU and memory from `/api/docker/stats`, or `not created` for a service Docker has no container of; no mark while
Docker does not answer. A click on a mark unfolds its service in the panel, and a click on a service's row opens
`compose.yml` at the service.
A file is written once checked: `compose.yml` by `docker compose config`, and by `docker stack config` beside a
`compose.swarm.yml` with content, `compose.swarm.yml` by `docker stack config` merged over it, with `.env.global` in its
environment, unless it is blank, which takes the app off the swarm, a `.yml`, `.yaml` or `.env` file by a read of its syntax. The compose files are written beside, as
`.compose.<pid>-<n>.pending.yml`, then renamed in place once checked; the others are rewritten in place, so that a
container that bind-mounts one sees the change. A path is refused with a 400 when it leaves the app's folder: `..`, a
segment that starts with a dot, an absolute path, a symlink that leads out of it, to nothing, or to a hidden file. A
file is checked by its own extension, not by that of a link to it, and its copy is written whole before it is copied
over the file, so that a full disk leaves the file as it was. compose's complaint is
shown as it says it, the app's files by their paths in its folder, and the values of `.env.global` and of the server's
environment of 4 characters or more replaced by `***`, as an interpolation error echoes the value at fault: it is about the operator's own file, and the only way
to say what to fix in it. A save, a new file or a new app takes its turn among the store's changes, and is refused with
a 409 while a sync runs. Edits land in the clone, as a saved `hangar.yml` does.

**Settings → Store** clones the store, or pulls it with `--ff-only` once cloned, apart from the request: the sync goes
on once the page is closed, and `GET /api/store` gives its state, which the page reads again each second while it runs.
One sync runs at a time: a second request gets the one running. While it runs, a save of `hangar.yml`, an install or an
uninstall is refused with a 409, rather than race it; those changes otherwise take turns. A sync's end is notified
(`storeInstalled`, `storeUpdated`, `storeInstallFailed`, `storeUpdateFailed`). The page shows why a sync failed, its code and its English message, never git's output, which the log
holds.

**Settings → Configuration** saves `hangar.yml` once it is valid, its users included, and links the apps and shared
files it lists; an invalid file is refused with the field at fault, and not written. **Settings → Environment** saves
`.env.global` merged into the file as it is on disk, after its copy aside, `.env.global.<time>.bak`: the page sends only
what changed since it read the file, so a variable added, changed or removed by hand meanwhile stays as the file has it,
and only the ones removed on the page are lost. A save that changes nothing writes nothing, and makes no copy. A new
variable needs a name compose takes; one the file holds already, as `OLD-KEY` written by hand, may be changed or
removed. Its values are hidden until shown, as most are secrets, and its answer is never cached (`Cache-Control:
no-store`). Both tabs read anew each time they open, as a sync or an install may have changed their file: the
Configuration tab the file as it is written, and the Environment tab the variables the server keeps, read again each
time the file changes.

### Notifications

The server keeps one list of notifications for every user, as there are no roles: the last 100, in
`app-data/hangar/notifications.json`, which it reads as it starts and replaces whole at each change, written beside then
renamed in its place; it saves what is left to save once it stops serving, on `SIGTERM`. A file it cannot read as a list
is put aside, as `notifications.json.<time>.bad`, and a new list starts; a notification of a key this version does not
know is kept as it is. Each notification has an id, its level, its message as a key and its params (`storeUpdated`),
which the page words in English, the page it leads to, and whether it was seen and read; one filed with a dedupe key
replaces the one before it of that key, and comes first. The ids grow within an epoch, a random id the file holds, drawn
anew each time they start again from 1, as after a file put aside.

The navbar's bell reads the newest 30 and their epoch from `GET /api/notifications`, then follows
`GET /api/notifications/events?since=<id>&epoch=<epoch>`, which opens with the server's epoch, then gives those filed
after the newest it holds, then each new one as it is filed, pushed in process; a page of another epoch is given every
one kept, and drops what it held. A notification carries its dedupe key, by which the page drops the older one it
replaced. Each page open shows a new one as a toast, which marks it seen, so that a page opened after does not; it
counts as unread until a user closes the bell, or follows the link of one of its notifications, which marks every one
read, for everyone.

### Docker

The server reaches the daemon that `DOCKER_HOST` names, `unix:///path` or `tcp://host:port` without TLS, else Docker's
own socket; a `DOCKER_HOST` it does not support, or `DOCKER_TLS_VERIFY` set, stops it at the start. **Apps** and an
app's page read the containers of the compose projects, and `GET /api/docker/overview` the usage of the whole host
(`info`, and the lists of its images, containers and volumes), from quoll-cache: one load of the daemon shared by the
requests that wait for it, served as it is for a minute, then for two more while it is loaded again behind its reader;
the overview, which lists every image, container and volume, for five minutes, then for an hour. A failed load is not
kept, and a failed reload keeps the last value. The server loads the four values at its start, the swarm with them, with
no reader. The containers, the images or the overview, when their first load fails, are tried again by quoll-cache
with no reader, as it tries a warm key with no value kept since v0.15.0: 2 seconds later, doubled at each failure up to
their fresh, until a load keeps a value, whether the events come or not. The swarm is loaded once. It keeps the
containers, the images and the overview warm: each is loaded again at 9/10 of its fresh after its last load ended, 54
seconds for the containers and the images, 270 for the overview, so that none gets older than its fresh. After a
failure, the next reload waits 2 seconds, doubled at each failure in a row up to a minute, five for the overview; a
read with nothing to serve loads at once. A failure that no reader waits for is logged at warn, with `retry_in`, the time until the next reload, and its
error names the value. While nothing is kept, as before the first load succeeds, a page's read waits for the load,
shared by every reader, up to about a minute and a half when the daemon hangs, the client's three attempts of 30 seconds
and its waits between them, rather than answering the last error at once. The swarm, fresh for 10 seconds and then stale
for ever, is not warm: after its first load, it is loaded by the reads of `/cluster`, which get the last view at once,
even after a quiet spell, and reload it behind them once it is past its fresh, by the daemon's events, and by a follow
stream that shows it, which loads it whatever its state and reloads it every 9 seconds; never with no page, no stream
and no event. A first load that fails is not tried again until one of them. While its reloads fail, `/cluster` shows
its last view with the disconnected mark. A page never waits on the daemon,
at the start or after a quiet spell, once a value is kept. Hangar's own commands, a compose batch after each app, an
update, a change of the swarm, read again what they changed before they go on, 5 seconds at most: a daemon that hangs
holds them no longer, and the page reads what is kept until the load ends. An uninstall decides whether to remove the
app's stack from the daemon's answer then, not from what is kept: it asks for the services that carry the stack's label,
and nothing else of the swarm, within the client's deadline of 30 seconds, whatever its retries. A daemon that fails or
does not answer in time leaves the stack unknown: the uninstall removes none, and notifies that it may be left when the
app ships a `compose.swarm.yml`; for an app that has none, the log alone tells it. The updates an app is due wait 5
seconds at most for the images when none are kept: past that, a page shows no update until they load. The server follows
the daemon's events from its start too, and loads again what they make stale, whatever the wait after a failure: the
events of a quarter of a second gathered in one load, two seconds for the overview; when the events are followed again
after the daemon went away, everything is loaded again, and when the daemon refuses them for good, the values are still
loaded and kept warm.

The Docker pages read their routes again as the page's follow stream says a value changed (below), and nothing else
reads them again on a timer: a change made outside Hangar shows as soon as the server has loaded it, a quarter of a
second after the daemon's events while the server follows them, within about a minute when the daemon refuses them, and
the swarm, which no event tells of a task, within the 9 seconds of its reloads while `/cluster` is open. Hangar's own
commands read them again at once: the end of a compose batch, which the server's containers have settled before, or its
output cut short, an install, an uninstall, a save of `hangar.yml`, the end of a store sync, and a save of a compose
file. A batch started from another tab shows as it starts. An open stack's tasks are read again every 10 seconds,
`swarmTasksPollMs`, as no event tells of a task. While the server's reloads of a value fail, the pages that show it,
`/apps`, an app's page, `/cluster` and the dashboard's Docker card, keep its last value with a small **Disconnected**
mark, gone at the first reload that succeeds; a daemon down shows as a failed read with its Retry only once the cache no
longer serves its last value, at the next read. The stats of the installed apps' containers, a frame a second, the
installed apps read again at each change of the containers or of the store's files, an app linked by hand included, and
the logs are streamed from the daemon, never kept. A log, a container's or a swarm service's, starts with its last 200
lines, or as many as its `tail` query asks, from 1 to 200, a service's of each of its tasks, then is followed; a
container's ends with an `end` event once the container stops, and an app Hangar did not install, or an id of no
container of the app, is a 404. A daemon that does not answer is a 503, `docker.unavailable`. An app the last image
check found an update for has the badge **Update**, and the filter **Update** keeps those apps or the others (see
[Jobs](#jobs)). An app's page shows its backups (see [Backups](#backups)), and a container's console comes with the
terminal.

`POST /api/follow` is the stream of the changes of what a page shows: the route `follow` of the group `Changes`, in
`crates/server/src/changes.rs`, which a client calls as `api.changes().follow(&Follow { cards, swarm })` and the page as
`changesFollow(follow)`. Its body, `Follow`, names the cards the page shows, each by
its service, its placement's key and its read, and whether it shows the swarm. Each event names a value to read again,
`kind` and, for a card, `service`, `widget` and `read`, as the body names it, so that two reads of one widget are two
values, and `failing` when its route fails, the server serving no value of it: the page keeps what it has, with a mark, and the
error stays in the server's log. Its first events are the state of each value, then come its changes. Each value is
told by what keeps it. quoll-cache's `Changes` tells a follower what a read is served (quoll v0.16.0): the value, even
while its reloads fail, each one that differs, the failure once no value is served, and the first value after it. A read
made of several values is built by one function from the parts read so far, a value or an error each as served: it
says whether the read still waits for a part it needs, and what it answers once it has them. Its route reads the first
part with `get`, then the second only when the function needs it (`read_joined`), so that it never starts the load of a
part it does without, and the stream runs the same fold on what each follower tells (`told_joined`), so that the route
answers when the stream tells, and what it tells. The functions
are `ContainersView::of`, the containers and the store's apps (`StoreFiles`), a value of quoll-cache like any other,
which answers a failure of the containers without waiting for the apps; `SwarmRead::of`, the swarm and the apps, which
say which stacks a manager manages, a worker or a node outside a swarm answering from the swarm alone; and
`ImagesView::of`, the images and what the registries served at the image checks, no digest counting before the first
check. A read takes only the parts its value is made of. A read that fails lists no version, and the stream tells
`failing` for the kind whose part serves nothing: the read cannot map a failure one way and the stream another.
`told_joined` joins two followers so: once the function answers, each change of either that changes what the reads
answer is told, a change of the containers, an install, an uninstall, an app linked by hand and a `hangar.yml` edited by
hand, and `failing` while the reads fail. A change to an app that is not installed tells nothing. For that, each stream keeps
the last value each follower told, and the last change it told from them, as RxJS's `combineLatest` keeps them, and
drops them as it closes: nothing is kept beside quoll-cache. Installing an app that can run in the swarm tells the
swarm. The images are told at each change of their `Changes` and at the end of an image check that finds other digests,
never `failing`, as a read of the apps does not fail on them: no digest while they cannot be read. They are the one
part a read does without: their first state is told at once, from what their follower tells at its first poll, the
images not told yet taken as not read, as a read that does not get them in time. The overview is told
by its `Changes`. The batches are no
value of quoll-cache: they are told once at the open, then as a batch starts and ends, and as an ended batch is
forgotten, 5 minutes later, unless the listing's cap of 20 forgot it before. The image check and the batches
reach the stream through `DockerChanges`, the server's broadcast, whose `Containers`, the stats feed's, the stream leaves
to the two sources above. The containers, the images, the overview and the batches are told to every stream, the swarm
to one that asks. A card is followed when `hangar.yml` places its key as a widget of its service, read once as the
stream opens from the apps' copy, and left out otherwise. The body names 100 cards at most, and a body with more is
refused with a 400; a card named twice is followed once. A followed card or swarm is loaded whatever its state, never
loaded, failed or past the cache's bound, and never evicted, as quoll-cache keeps a followed key (v0.14.0). It is
reloaded at 9/10 of its fresh, as a warm value is, or at the end of its wait while it fails, and no longer once the last
stream that follows it closes. A first load that fails is told `failing`. A reload that keeps the value tells nothing,
nor does one that fails while the value is still served: a card and the swarm, stale for ever, are served through a
whole outage of their service, the containers and the images until their stale ends, 3 minutes after their last load,
and the overview for an hour. The body's read of a card must be the one its route reads, field for field, or the stream follows a key
nobody reads.

Each event carries the `version` of the value the server keeps, and each read a stream follows answers its value with
the versions of the values it was built from: `{ value, versions: [{ kind, version }] }`, `Versioned<T>` in the
contract, each entry a `ShownVersion`, named as a `Change` names its value. The 15 reads are `GET /api/docker/apps` and
`/api/docker/apps/{project}` (the containers and the images), `/api/docker/overview` (the overview),
`/api/docker/compose` (the batches), `/api/docker/swarm` (the swarm) and the 10 cards of `/api/services/<service>/{widget}` (the card): the values the stream tells their pages to
read again. A read is up to date with a value while the version it holds equals the one told, which the page compares,
below; its readers take each value's `value`. A version is a hash of the content, by `#[derive(Hash)]` and
`std`'s `DefaultHasher`, one function per kind in `crates/server/src/changes.rs` that the stream and the routes both
call, each on the values it holds: equal contents have equal versions, whichever load kept them, after a reload, an
invalidation or a restart, and the server keeps no state for them. The hash is consistent with `PartialEq`, by which
quoll-cache's `Changes` tells a change: a number is a `Float`, compared and hashed by its bits, written as the number
itself, and `ImageDigests` keeps a `BTreeMap`. The containers' version hashes the containers and what the reads take of
the store's apps, the installed apps and the categories; the images' the digests and what the registries served, the
digests left out before the first image check, as no app shows an update then. A read hashes the values it served: the
projects hash the containers and the apps they read, and the images as they got them, none when they did not load in
5 seconds. The swarm's version hashes the swarm and the stacks the read marks manageable. A manager reads the store's
apps for them, and fails when they cannot be read; a worker, or a node outside a swarm, manages none, and does not read
them. The swarm's version covers the apps it marks manageable, so the swarm read lists it alone. The images' version hashes the digests the registries served, not which check
served them: a check that finds the same digests tells nothing. A value served while its reloads fail keeps its version, which the
stream tells as a read gives it. A failing value, one the server serves none of, has no version. Another build of the
server may hash otherwise, which costs a page one read per value at its next opening.

The page opens one follow stream per tab, in its frame: `useFollowChanges` (`web/src/routes/_app/-shell/`), on
`useEventFeed` with the body as its request. The body is built from the queries active in TanStack's cache: each card's
read carries its `ShownCardInput` in its options' `meta.followed`, and the swarm is followed while `/cluster`'s view is
read. It is written as one canonical string, each card once, in one order, the first 100 of them as the server refuses a
body with more, so the stream opens again only when the set of values changes: as the dashboard's cards mount, or as the
page leaves them. It is closed while the tab is hidden, and connected again a second after it is lost, doubled up to 30
seconds; a 401 goes to `/login`, as any read refused so, a 200 that is no event stream counts as a failure, and another
4xx, a body the server refuses, is not posted again on its own: every value the page follows shows its mark, and the
body is posted again only as it changes or the tab is shown again. A 408 or a 429, which a proxy may answer, is tried
again as a lost stream is. Each event, the first ones of an opening the state of each value, keeps the version it tells
under the value's key of its own, `["follow", kind, ...]`, a card by its service and its placement's key, and compares
each read `staleAfter` names for its value, once that read no longer fetches: the read is made again only when the
version of that value it holds, in its `versions`, differs from the last one told. That one rule covers every way a read
and an event cross. A page reads each value once as it loads, as its stream's state tells the versions it just read, and
a page seen again within 15 seconds is not read again (#261). After a gap, the stream lost, the tab hidden or a new body
as cards mount or the page changes, the state of the next opening reads only what changed meanwhile. TanStack's own
reads again on a focus and on a reconnect are off for these reads, in their options (`valueRead`), so a tab shown again
past 15 seconds, or a network back, reads only what the stream says changed. A read that ran as the event came is
compared with what it answered, a first read, which TanStack does not cancel, or a prefetch as a link is hovered, which
no page observes, included, so no change is lost; and an event that comes after a read that already holds its version
reads nothing. A read with no data, as one whose first load failed, or in error, as one whose read again failed while
Hangar restarted, holds no version and is read again: the version a read holds is that of what the page shows. So the
page of an app that is not installed, whose 404 carries no version, is read again at each notice of the containers or
the images, twice as a stream opens, which tells both. The containers and the images make the apps stale, an app's page
included, the overview the host, the batches the compose batches, a card its reads, and the swarm the swarm view by its
key alone: its read lists the swarm's version alone, and a stack's tasks under it hold none and are polled. Each event
also keeps whether its value fails under that key, which no route serves: `DisconnectedMark`
(`web/src/modules/common/components/`) reads it beside the value. A `failing` event tells no version, so it reads
nothing and the page keeps its last value; the marks stay as they were while the stream is closed. A card is named there
by its service and its placement's key alone, as a page shows one read of each placement.

**Apps → Up**, **Restart** and **Down** run `docker compose up -d`, with `--pull always` and `--force-recreate` as Up's
menu ticks them, `restart` or `down` on the apps selected, or on an app from its page, as a batch: `POST
/api/docker/compose` checks every app first, a 400 for a name compose does not take, a 404 for an app not installed,
and none runs, then runs them one at a time in the order of `hangar.yml`, `down` in
reverse, each once, carrying on after an app that fails. Anything but a plain Up asks first. The batch runs on the
server apart from the request: closing the panel, or the page, stops nothing. A batch holds its apps until it ends, as
an install or an uninstall holds its own: another batch, an install or an uninstall of one of them is refused with a
409, `compose.app_busy`, so that an uninstall's `down` and its unlink never let a batch's `up` in between, and the
pages disable the buttons of an app a batch holds, whichever page started it. A sync of the store, which pulls and
links the files compose reads, is refused while a batch runs, `store.batch_running` naming its apps, and a batch while
a sync runs, `compose.app_busy`. Its answer is its output as it comes:
the `batch`, its apps in the order they run, a `started` per app, compose's lines, its `finished` with the app's
outcome, then an `end` with the report; the panel shows it app by app. A line goes out with the values of
`.env.global`, as it is when the batch starts, and of the server's environment, of 4 characters or more, replaced by
`***`, and the credentials of a URL taken out, as compose's complaint about a file is. After each app the server reads
the containers again, unless the daemon failed its last read and its wait runs, then notifies `composeSucceeded` or
`composeFailed`, and the `end` comes once every app is: a page told reads the new state. A failure says why as a code,
never with compose's output, which the panel shows above it. The server keeps a batch while it runs and five minutes
after, the last 20 that ended at most, listed by `GET /api/docker/compose`, with its report once ended; a page that
comes back while one runs offers its output, which `GET /api/docker/compose/<id>` reads again from its start, as far as
its last MiB, the most a batch keeps.

### Jobs

The server runs its jobs in its own process, in memory, with no Sidequest, worker or table, on crons read in its time
zone, `TZ`, else `/etc/localtime`, else UTC. The **image check** runs as the server starts, then every four hours at
the 17th minute, `17 */4 * * *`; the **update of the apps** runs every night at 04:47, `47 4 * * *`; the **backup**
of an app runs on the `schedule` of its entry in `hangar.yml` (see [Backups](#backups)). A job is its kind and its
params, `{ "kind": "backup", "params": { "app": "alpha" } }`: the backup of each app is a job of its own, with its own
cron and its own run. A job waits its turn in its queue, which runs one job at a time, in the order they were asked
for: `default` for the image check and the update of the apps, `backups` for the backups, so that a long backup holds
up no check. A job asked for while a run of it waits or runs gets that run. The crons are read as node-cron 4.6 reads them, and checked as the
`schedule` of a backup in `hangar.yml` is: five fields or six, the names, the nicknames, `L`, `W` and `#`, and the
day of the month and the day of the week both asked for. A time the clock skips or repeats is read as node-cron reads
it: a time skipped reads as the one an hour after, and a time repeated fires once, at its later occurrence east of
UTC and its earlier west of it. A cron reads the clock again each minute it waits: a clock set back once it fired
does not fire it twice, and one that moved on, as after a suspend of the host, fires it within a minute.

The image check lists the containers of the installed apps, each with its image as it was created with it, from its
inspection: the daemon's list names the image by its id once its reference names a newer one, as after another app's
pull. Then it asks the registry for the digest it serves for each reference they run, once each, through the daemon
so that its credentials apply (`GET /distribution/<ref>/json`). The calls are `registryThrottling` apart, and each
registry has 10 s to answer. A registry that does not answer, or refuses a private image, as when its credentials
were revoked, says nothing of the reference: it has no digest until a check gets one. The first 429, or a
`toomanyrequests` the daemon passes on, stops the check: the references it did not reach keep their last digest, and
are asked first next time, those no check answered before the others, then those answered the longest ago. A
reference pinned to a digest is not asked, nor an image built on the host: one of a service whose `compose.yml` has a
`build`, and, on Docker's classic image store, one with no registry digest. On containerd's, Docker 29's default,
which the daemon's info names, an image built on the host has a registry digest as a pulled one does, and only its
`build` tells it. The answers are kept in memory. An app has an update when one of its containers runs an image whose
registry digests, or its id, as on containerd's store, are not the digest the registry serves. The server compares
the image the container was created from, never its tag, as a pull moves the tag before the container is recreated.
The Docker pages show it as `updateAvailable`, from their next read. The check
notifies `updatesAvailable` when apps have an update, in place of its notification of before.

The update of the apps checks the images again, then runs `docker compose up -d --pull always` on each app the
registry has moved past. It runs them one at a time, in the order of `hangar.yml`, carries on after one that fails, and
notifies `autoUpdate` once for them all, naming those that failed and those it skipped. It skips an app another
command holds, a backup with `stop`, a batch, an install or an uninstall, and updates the others: the app skipped is
updated by a later run, once nobody holds it. It holds the apps it updates as a compose batch does: an install, an
uninstall or a batch of one of them is refused while it runs. A batch of the page is not so: it is refused whole when
another command holds one of its apps. The notification is an error when an app failed, a warning when one was skipped,
and a success otherwise. The update fails with `compose.app_busy`, and updates no app, when a sync of the store runs.

**Settings → Jobs** lists the last 50 runs, the newest first, from `GET /api/jobs`: the job, its queue and its state,
when it was asked for and when it ended, why it failed, as a code, and what it did, for a job that says so. The update
of the apps says, in its run's `result`, the apps it updated, failed to update and skipped, each by name in the order
of `hangar.yml`; a run canceled says what it did before it stopped, and one canceled before it tried an app has no
result. The ids count from the time the server
started, in milliseconds, so that a page opened before a restart names no run of the new server. **Run again** asks
for the job of a run again, `POST /api/jobs/<id>/run`. **Cancel**, `POST /api/jobs/<id>/cancel`, takes a run that
waits out of its queue, and tells one that runs to stop: the image check stops at once, the update of the apps once
the app it updates is updated. The tab reads the runs again each second while one waits or runs, and every 30 seconds
otherwise, so that a run a cron asks for shows. A restart forgets the runs and the registries' answers, and the check
at the start brings the answers back. When the server stops, on `SIGTERM`, the crons end, the runs that wait are
canceled, and those that run are told to stop and waited for, with no limit of its own: a backup starts again what it
stopped before it ends. A job asked for from then on is canceled at once. A backup's `docker compose stop` or `start`
that runs is not interrupted, though: Docker gives a container 10 seconds after `SIGTERM`, then kills it, which would
leave the services it stopped down. The container of Hangar needs a stop grace period longer than the
`stop_grace_period` of the services it backs up with `stop`, as `stop_grace_period: 2m` in its compose file.

### Backups

A backup zips the data folder of an app, `app-data/<path>` or `app-data/<app>`, as its entry in `hangar.yml`'s
`backups` says (see [the store's docs](store.md#backups)), into `app-backups/<app>/<time>.zip`, as 1.x
named them: written as `.zip.partial`, renamed once complete, and the oldest removed beyond `keep`. Its include and
exclude globs match dotfiles, and it follows no symbolic link. Its work on the disk runs on Tokio's blocking threads,
and the backups of one app take turns.

With `stop`, it stops the services that run, or that restart between the attempts of their restart policy, never the
container Hangar runs in, then starts them again whatever the outcome. It lists, stops and starts them by the project's
name alone, `docker compose -p <app> ps`, `stop` then `start`, with no `-f`: compose then reads no compose file, no
`COMPOSE_FILE` and no `.env`, and takes the project from its containers' labels. It stops the dependents
before what they depend on, starts them in the order of their dependencies, a service with a health check waited for
before those that need it healthy, each with the grace and the signal it was created with; and a compose file changed
or removed meanwhile, by a sync, the editor or a shared file it includes, cannot keep them from starting. This was
checked with Docker Compose 5.7, Alpine 3.24's `docker-cli-compose`, which the image ships.

A backup with `stop` holds its app, from before it reads which services run to after it starts them again, as a
compose batch holds its own: a batch, an install or an uninstall of it is refused meanwhile
with a 409, `compose.app_busy`, as a batch's `up` would recreate the containers and zip a live database, and a `down`
would remove the containers it starts again. A backup with `stop` of an app another command holds fails at once with
`compose.app_busy`, without waiting. A sync of the store does not wait for a backup, nor a backup for a sync: a backup
may run for hours. A backup without `stop` holds nothing. While a backup with `stop` holds an app the update of the
apps would update, that night's update skips it, updates the others, and names it in its notification and its run's
result: the next night's updates it.

It runs as the job `backup` of its app, in the queue `backups`, on its cron, and when **Back up now** asks for it on the
app's page, `POST /api/backups/<app>`: a 404, `backups.not_declared`, when `hangar.yml` declares no backup of it, and a
409, `backups.queued`, while a run of it waits or runs. The crons are read from `hangar.yml` as the jobs start, and
again at each whole `hangar.yml` that differs, as quoll-cache's `Changes` gives it: a save, a sync, a change the watcher
sees, as an edit by hand, or a restart; a file being written leaves them as they are.
The backup of an app it no longer gives a `schedule` has no cron. A backup that runs six hours is canceled,
`backups.timed_out`: it removes what it wrote, and starts again what it stopped, which it is always given time for. A
**Cancel** in **Settings → Jobs** stops it so too, and is no failure.

A failed backup is notified, `backupFailed`, with the code of its error, which the page words; a service it stopped
that did not start again, `backupRestartFailed`, naming the services. Its run keeps the code, for **Settings → Jobs**.

The app's page reads `GET /api/backups/<app>`: the plan `hangar.yml` declares, `null` for an app it no longer backs
up, the archives, the newest first, and the run of its backup that waits or runs, read again every two seconds while
there is one. Nothing for a name that is no app id. `GET /api/backups/<app>/<archive>` sends an archive, its name
without `.zip`, as `application/zip`, its `Content-Length` given and never compressed, saved as
`<app>-<archive>.zip`; `DELETE` removes it. Both answer a 404, `backups.unknown_archive`, for an archive that is not
there. The card shows whatever Docker answers, and nothing for an app with no backup and no archive.

### Widgets

The server knows the services, the page the widgets. The dashboard reads `GET /api/widgets`, the widgets `hangar.yml`
places, in its order: each with its column, its link, and a key, `<type>-<hash>` of its options but not its column, a
second placement of the same options taking `-2`. Each card then reads its service on its own, a slow service holding
its card alone, through the route of that service, `GET /api/services/<service>/<key>`, with a read: the parts of the
service it shows, as `?counts=true&latest=100`. Each part asked is in the answer, the others are `null`. A read holds
booleans and limits only, each limit capped by its part (`latest` from 1 to 100), any other a 400 as the query is read:
what names data, a user, the symbols, the repositories or the cards, comes from `hangar.yml`.

The key leads to the widget's declaration, which one `match`, `Declared::of`, reads into its service. A store app's is
called at its `url`, else `https://<container>.<DOMAIN>`, the container's that the store's app declares, with its key
from `.env.global`, `<CONTAINER>_API_KEY` under either prefix of the container's name, `SYNCIN_` or `SYNC_IN_`;
GitHub's at the server's own address with `GITHUB_TOKEN`, and Finnhub's with `FINNHUB_API_KEY`. A key of another
service's widget, the clock's or Docker's stats', is a 404, `widgets.unknown_placement`. The address and the key are
read by a card's load, never for a value kept fresh. Each service's contract is a quoll contract of its own in
`crates/server/src/services/`, and its `impl Card` says how a load reads it; `Cards<C>`, the same for every service,
does the rest. A load resolves the service, takes its client, and reads every part the card asks with that one client.
`Cards<C>` keeps one client per service in quoll-cache, keyed by the resolved `Service`, its address and its key:
fresh for ever, 16 at most, built by `C::client` in the cache's loader alone. Every load and image of the service calls
with it, on its connections; a changed address or key is another `Service`, so another client, with nothing to drop.
A call is given 10 seconds and tried again once.

Each card is kept by quoll-cache, one cache per service's route, keyed by the widget's declaration and the card's read:
two placements of the same options share it, and a declaration changed in `hangar.yml` is another key, read anew. A card
is fresh for the widget's `ttl`, 30 minutes unless `hangar.yml` says, then served at once while it is read again behind
its reader, for ever, until the server restarts: a service that stopped answering keeps its last answer. After a failed
reload, a read starts no other one for 2 seconds, then twice as long at each failure, up to the `ttl` or 10 minutes,
whichever is shorter. A failed first load is not kept. A route keeps 1,000 cards at most besides those a stream follows,
and the least recently read go first. Nothing is called without a reader or a follow stream: a card is not warm, nor
loaded at the start, but is loaded while a stream follows it, and reloaded at 9/10 of its `ttl`, or at the end of its
wait while it fails. The readers of a card share one load, which runs on its own, so a
page that leaves does not cancel it. A read of a card takes `hangar.yml` from what the server keeps of it, before its
cache, and its load the store's apps and `.env.global`, to resolve the service.

What the server reads of the store it keeps, in `StoreFiles` (`crates/server/src/store_files.rs`): one value each of
quoll-cache, `hangar.yml` parsed, its users, the variables of `.env.global`, and the store's apps with the `hangar.yml`
they were read from, with no expiry and no retry: read at the start, watched or not, then kept until a change reloads
it, never after a time, decided with the maintainer on 2026-12-06 (#324). A read loads only a value with none kept, and
never replaces a kept one, its own or another. A change is one of four events: the server's own write, `changed()`; the
watcher's burst of events, an error or an overflow included; a store sync, even with nothing to pull; a restart. Each
runs one reload, `Values::reload()`, the only code that replaces a value, decided with the maintainer on 2026-12-06
(#324's rethink): `hangar.yml`, its users and `.env.global` together, then the apps, each load awaited. Each load that
fails logs one `WARN`, from its error alone, in one text true whether or not a whole value is kept: its readers keep its
last whole value, or, while none was read whole, each read tries the file again. The apps failing on `hangar.yml` are
not logged, as its own failure says it. The log is given no value, so it can start, join or serve no load, decided with
the maintainer on 2026-12-06 (#327). So a store cloned outside Hangar logs one for `.env.global` at each event until a
sync or a deploy writes it, and Hangar's own first sync up to three, for `hangar.yml`, its users and `.env.global`: git
clones into `app-store/`, which counts as cloned while git still checks the files out. A value derived from another goes after it there, and reads it with `get()`. There
is no net for a change the watcher misses, as a write through another mount of the data directory than the server's, or
a watcher that does not start, which logs one `WARN`: it is read at the next of these events. `App::with_runtime` builds
one, which every state that reads them shares.

One rule holds for every reader, decided with the maintainer on 2026-12-03 (#277): a file of the store is read whole or
not at all. git leaves `hangar.yml` not there, then empty, then cut short at a page, in a pull, and an editor saving in
place leaves it empty: one read helper of the three files, `read_whole`, fails a load that finds a file not there or
empty with `BeingWritten`, and a file that does not parse fails it with its own error. Either way quoll-cache keeps the
last whole value, which every reader gets: the crons keep what they have, a backup runs, a session stands, and a batch's
output is masked by the last whole `.env.global`. Before any whole value a reader gets none, and no file of a store not
cloned yet declares anything: before the clone, a file not there reads as the defaults, no user and no variable. The
apps are a value, never an error that carries one, decided with the maintainer on 2026-12-05 (#297): their load lists
`store/` and `app-installed/` with the `hangar.yml` the `config` value keeps, `config.get()`, which the reload of the
same event has just replaced, as it reloads `config` before the apps, decided with the maintainer on 2026-12-06 (#324):
the load of the apps never reads `hangar.yml` again. While the file is not whole, that is the last whole one, or the
defaults while none was read whole and the file is not there or empty. So the apps rest on the `hangar.yml` of their
event, never one older than the one they last read, and a page that reads the apps never moves the crons of the
backups, nor leaves `config` apart from its users.
So an install while `hangar.yml` is written is listed at once, with the last whole categories, and quoll-cache tells
each change of the apps as for any value. The load fails only when `store/` or `app-installed/` cannot be read, or when
`hangar.yml` does not parse and was never read whole, `config.unreadable`; quoll-cache then keeps the last apps. An
app's `compose.yml` is outside the rule: `store/` is listed
whenever it is there, and an app that does not read is skipped and logged, as before, the others current. A file over 4
KB cut short at a page where it still parses, as a pull can leave `hangar.yml` for milliseconds, is read as whole until
the next event's load: the residual the study accepted, its option C, a file written within the last 100 ms taken as
being written, left for later, should such partials show in the field. No reader sees `BeingWritten`. The users follow the rule too, the maintainer's choice: on a parse error the last whole list stands,
so that a user removed in the same edit as a mistake keeps their access until the file is fixed. A `hangar.yml` broken
by hand, or deleted while Hangar runs, leaves the last whole one in use, and each load that fails logs a `WARN`; the
Configuration tab still shows the file as it is written. A load that failed is not tried again on a timer, even for a
value that something follows, as `hangar.yml` for the crons of the backups: the four values take
`Policy::fresh(Duration::MAX).retry(Duration::MAX)`, a wait that quoll-cache takes as never, so that its retries, 2 s
to 10 minutes while the value is followed, never read the file between two events, nor reload one value apart from the
others. A file with no value kept yet is loaded again at each read, the maintainer's choice of 2026-12-06: for a
`hangar.yml` broken at the start, each request reads the file until its users parse, and for a store cloned with no
`.env.global` while no value of it is kept, each read of its variables, a batch's masking or the Environment tab,
tries the file until a sync or a deploy writes it. A server started before the clone keeps the empty value it read then, and
reads the file at each event alone.

Every reader takes the value kept, `config()`, `users()`, `env()` or `apps()`, a decision that acts, or that guards a
secret or an access, as one that shows, decided with the maintainer on 2026-12-06 (#324), reversing #277's rule of a
load at each decision: once a whole users list is kept, a session's check reads no file, nor does a token refused. A
change no event told, on a mount that sends none, is then unseen until the next save, sync or restart, a removed token
included. An install and an uninstall read whether the app is installed from its link on the disk, once per action,
which a value older than it does not know, and check what they did by it alone. An uninstall reads the app's
`compose.yml` as compose will read it, as it is written now, the maintainer's choice of 2026-12-03: one that does not
load goes by its link alone, as compose could not take it down. The crons of the backups follow quoll-cache's `Changes`
of `hangar.yml`: its state first, a file never read loaded for them, then each whole file that differs, a failure passed
over; the stats feed follows the apps' in the same way.

| Reader                                         | Reads                                        |
| ---------------------------------------------- | -------------------------------------------- |
| a session, at each sign-in and request         | `users()`                                    |
| the masking of a compose batch, a swarm deploy | `env()`                                      |
| a backup's run, a compose batch's order        | `config()`                                   |
| the update of the apps, an install, uninstall  | `apps()`, installed read from the link       |
| the uninstall's way, compose or the link alone | that app's `compose.yml` as compose reads it |
| the crons of the backups                       | the `Changes` of `config`                    |
| the stats feed's installed containers          | the `Changes` of `apps`                      |
| the store's pages, the widgets and their cards | `apps()`, its `config` too, `env()`          |
| Docker's routes, the swarm, the image check    | `apps()`                                     |
| a backup's status, the Environment tab         | `config()`, `env()`                          |
| the Configuration tab and its save             | the file as it is written, not a value       |
| compose's check of the apps asked              | the links of `app-installed/`, not a value   |

A reader of both `hangar.yml` and the apps, as the projects' page, the check of the updates, the placements of the
widgets and a card's route, which finds its widget there, takes them from the one value of the apps, which keeps the
`hangar.yml` it was read with: two values loaded at different times never give it one newer than the other.
So a card fails while the apps cannot be read and were never read whole, one that reads no app, as GitHub's or
Finnhub's, too: one copy of `hangar.yml` for every card, as decided with the maintainer. The core reads the disk for the
writes it makes.

A change reloads the values, never drops them: a reader is never left waiting for a load, nor with none. The server says
so of each write it makes, `StoreFiles::changed().await`, which awaits the reload, so that the next read sees the write:
`StoreState::installed_changed`, which an install, an uninstall, a save of `hangar.yml` and a sync call, the sync before
its end is published, `StoreState::files_changed`, which a save of `.env.global` and the editor's writes call, whatever
they answered, and a deploy of a stack, which seeds `.env.global`. And a watcher sees the writers outside it, the CLI's
`hangar store install`, git, an editor over SSH: one `notify` `RecommendedWatcher`, owned by a thread of its own,
watches the data directory, `app-installed/` and `app-store/` itself, not recursive, and each folder of `app-store/`
recursive but `.git`, whose objects and refs would take thousands of inotify's watches, never `app-data/` nor
`app-backups/`. It takes the core kinds of events alone, `EventKindMask::CORE`: notify's default counts each read as an
event. An event whose every path is inside `app-store/.git`, git's own files, thousands on a pull, is passed over; the
`.git` folder itself, created or removed, is not. The thread gathers the other events, an error or a rescan included,
from the first until 100 ms after it, then runs the same reload as `changed()` and waits for it, on the server's
runtime, which the thread enters: the events of a pull give one load of each value, and those that come during the
reload join the next burst. Four windows of quoll-cache's `refresh_after`, one per value, could not load the apps after
`hangar.yml`. A folder of the store that appears, `app-store/`, one of its folders, or `app-installed/`, created, as by
a new clone after a `rm -rf`, or renamed into place, as by `mv app-store.bak app-store`, is watched before the reload of
the burst of the event that put it there, so that the reload reads what was written in it before its watch. A folder not
there is watched once it appears; a watch that fails otherwise, as past inotify's `max_user_watches`, logs a `WARN`.
Once its first watches are in place, or at once when the watcher does not start, the thread runs the restart's reload,
which reads every value, a `.env.global` written before the watches included; a task on the runtime runs it when the
thread itself does not start, and outside a Tokio runtime each value is read at its first read. A data directory not
there at the start is not made, as it is the operator's to mount: the watcher gives up, logs one `WARN`, the restart's
reload still runs, and a change the server does not make is read at the next save, sync or restart alone. The thread
stops once the last `StoreFiles` is dropped.

Behind a card there is nothing else kept but its service's client: no call. Two cards that name one service, one
repository or one symbol each call it in their own load, and a card asking another limit is another card. A service that
does not answer a part asked, or not as the server reads it, fails the card's load, which keeps its last card whole: a
module leaves out only the facts of the data it names. A 404 is an item the service has not (`Found::found`), and one
item of a fan-out, a repository, an owner or a symbol, is left out on a 404, a 403 or a 451 too, an item the service
withholds from the key (`Found::item`), unless the service withholds every item of the fan-out: that is a refusal of the
key or a limit, which fails the card (`gathered`). GitHub's rate limit, a 429 or a 403 whose headers say so, fails the
card, and so does a 401, with its cause. Finnhub's closes its plan refuses, a 403 or a 451, give no curve, on every
symbol too, as the free plan refuses them all. The calls of one load, one per item, go through one `FanOut`
(`services/fan_out.rs`), at most `CONCURRENT_CALLS`, 4, in flight at once across all of its parts, Finnhub's three or
tcg-collector's two, so that a card of many items never makes the rate limit it would then fail on. A failed load is a
`CardFailure`, with the service's `NAME`, the widget's type and the read, logged once: by quoll-cache when no reader
waited for it, as a reload behind a stale card, else by the first reader that waited; and answered 502,
`widgets.unavailable`, when no card is kept. Docker's stats read `GET /api/docker/overview`, and the apps due an update
from `GET /api/docker/apps`, as the image check marks them, both read again as the daemon's changes come.

`GET /api/services/images/<key>/<id>` relays a Jellyfin poster, a Frigate thumbnail or a tcg-collector card, so that
the browser needs neither the service's address nor its key. The id is the one the server wrote in a part, its kind
before its service's id, `poster.<item>`, `thumbnail.<event>`, `card.<game>-<product>`, passed as it is; an image of
another service than the widget's is a 404. The service's id is letters, digits, `_`, `.` and `-`, but not `.` or `..`,
checked rather than escaped, as it goes in the service's path. Only a raster image is relayed, JPEG, PNG, WebP, GIF or
AVIF, and one of no type as a JPEG: anything else, a page of a proxy or an SVG, which may hold a script that would run
on Hangar's origin, is a 404 like a missing image. The answer carries `X-Content-Type-Options: nosniff`, and the browser
keeps it a day, `Cache-Control: private, max-age=86400`.

### The search palette

The navbar's palette opens on Ctrl+K, ⌘K on Apple devices, or from its button, on every source; Alt+A or Alt+P, ⌥A or
⌥P, opens it on the apps or on the pages alone, as typing `@` or `/` first does. The apps are the installed ones of `GET
/api/store/apps`, which the store reads from its folder alone, so that the palette lists them with Docker down; each
has its `url`, `https://<container>.<DOMAIN>`, when its main service sets `traefik.enable=true`. The palette sorts them
by name, whatever its case. Its preload reads them, unless they are cached, and it reads them again each time it opens
on them, unless its last read is less than 15 seconds old. Its read is the store page's, of no filter, so that what that
page read shows at once, and an install or an uninstall reads them again.
Enter goes to an app's page in Hangar, and Ctrl+Enter, ⌘↵ on Apple devices, to its editor; Ctrl+Shift+Enter, ⌘⇧↵,
opens an app the reverse proxy serves in a new tab, and does what Enter does on any other. The pages, the navbar's, each
settings tab and the user's settings, are the page's own. Each module gives its source as a pure function of what it
reads, in its `helpers/`, and the shell composes them.

The palette's code, fuzzysort and Base UI's autocomplete with it, is a chunk of its own, out of what a signed-in page
loads first. The shell preloads it once it has rendered, when the browser is idle (`requestIdleCallback`, else after a
second), and as the pointer or the focus reaches the search button, so that the first Ctrl+K does not wait for it. The
preload and the opening share one load: a preload that failed holds nothing, and the opening loads it again. Once its
chunk is loaded, the preload mounts the palette, closed: it reads nothing and shows nothing. Mounted only as it opened,
the lazy palette would suspend, its chunk loaded or not, and React shows what a boundary held no sooner than 300 ms after
its fallback, so the first opening took 300 ms more than the next ones. The preload also reads the store's apps,
`storeQueries.apps([])` with a `staleTime` of `Infinity`, only when the cache has none or a change made them stale,
so that the first opening
shows them at once. A read that fails says nothing: the opening reads them again and shows its own failure.

### Hangar's update of itself

**Settings → Hangar** reads `GET /api/self-update`: the image Hangar was started from, from its container's compose
labels, its container named by the server's hostname, which Docker sets to its short id. It says instead why Hangar
cannot update itself: no container of that name, a container compose did not create, or an update that runs. **Update
Hangar** asks first, then `POST /api/self-update` starts the relay, `hangar-self-update`. The relay runs from the image
Hangar runs, by its id, with no healthcheck, and pulls Hangar's service, then recreates it alone with
`up -d --no-deps`, compose run under `env -i` with `PATH` and `PWD` alone, as by hand from the project's folder: it
reads the project's `.env` as it is, and none of the relay's variables. It mounts the daemon's socket, from where Hangar's own comes, and the project's folders at
their paths on the host. The relay a previous update left is removed first, with its anonymous volume, and a start while
one runs is refused with a 409, `self_update.in_progress`; the server takes the starts one at a time. The relay stays
once done, for `docker logs`. `GET /api/self-update` tells that relay as `run`, in both of its states: its `outcome`,
`succeeded` for an exit code of 0, `failed` for any other or a relay the daemon reports `dead`, `null` while it runs;
and `createdThisServer`, whether the container of the server that answers was created after the relay started. Both
times are the daemon's, Hangar's `Created` and the relay's `State.StartedAt`, compared as times: Go writes no trailing
zero of a fraction, so their text does not sort as they do. Compose runs in the relay, so a container created since was
created by that update. `run` is `null` when no relay is left, or for a Hangar compose did not create, whose relay is
not read, and is always written, never left out: later pages wait on it.

The page waits for the update. The POST alone starts it. After the 202, `waitForHangar`
(`web/src/modules/settings/helpers/wait-for-hangar.ts`) runs apart from React, in a loading toast, and goes on if the
user leaves the settings. Every 2 seconds it reads `GET /api/self-update` once, so each round decides on one answer,
from one server. The read goes through the query client, under a key of its own, so that a 401 goes to the sign-in page,
where the wait stops, and a failed read of the wait's does not put the card in error. The card takes from the wait only
a view in the words of the page's contract. Its own query may still fail during the restart, as it reads again on its
own, on a mount, a reconnect or a retry, and it reads again every 2 seconds while the view says an update runs. It is
cut after 2 seconds, and at the minute. One function reads the answer, its `try` around the fetch and the JSON alone,
and logs what failed: a read that fails or is cut, a proxy's 502 or HTML page, or JSON that is no view, is no answer,
Hangar away, which only changes the spinner's words to "Hangar is restarting…". The wait has four ends.
`createdThisServer` is the new server, and so is a view with no `run`, which only a server of another version sends: the
page keeps the time in `sessionStorage`, then reloads, on whatever page the user is. `succeeded` is up to date, and
`failed` is failed: Hangar runs as before. `null`, or no relay left, waits on. A minute after the start, whatever it saw
last, the wait ends on one message, no end after a minute, with a **Reload**. The page the reload loads drops a key
older than a minute, as a reload that landed on a proxy's page, and else says "Hangar was updated" once. It reads
nothing for it: the wait's `createdThisServer` decided it. A page of the version before this one only says that the
update started.

**User settings**, from the user's menu, picks the palette and the color mode, which the browser keeps in two cookies
and applies at once. The page is English only: there is no language to pick.

## State

Hangar has no database. Its users are in the store's `hangar.yml`, its notifications in
`app-data/hangar/notifications.json`, the last 100, and its jobs' history in memory, the last 50 runs. The rest is the
data directory's files, laid out by the core's `DataDir`.

## Architecture

```
crates/
├── core/     # hangar-core: the store, the data directory, compose and docker, the backups; quoll's client alone
├── api/      # hangar-api: the server's contract, one quoll::group! per area, and its OpenAPI document
├── server/   # hangar-server: the routes of the contract on the core, the jobs, the sign-in, and the page
└── cli/      # hangar-cli: the `hangar` binary, on the core
web/          # the page: a Vite SPA on the TanStack Query hooks orval writes from the document
```

The conventions, the Rust code's and the page's, are written down in [`AGENTS.md`](../AGENTS.md),
[`docs/rust/CODING_RULES.md`](rust/CODING_RULES.md) and [`docs/web/CODING_RULES.md`](web/CODING_RULES.md). Read
them before adding a crate, a module or a page.

## Adding a widget

The server knows the services, and the page the widgets. A widget is:

1. Its options in the core's `WidgetKind`, read from `hangar.yml` in `crates/core/src/store/config/widget.rs`, its type
   in the contract's `WidgetType`, and its service in `Declared::of` (`crates/server/src/services.rs`), whose `match`
   rustc checks whole.
2. Its card in `web/src/modules/widgets/components/cards/<x>-card.tsx`, which exports its entry with `defineWidget`
   and reads the parts it shows with `ServiceWidget`, its read `as const satisfies` its service's params, listed in
   `web/src/modules/widgets/widgets-registry.ts`. A limit the card chooses, as Frigate's five events, is a constant of
   its read, pinned by the dashboard's test (`web/src/routes/_app/index.test.tsx`), which checks each card's read. What
   it does with the parts, an order, a join, a count, is a helper of `helpers/`, `<service>-view.ts`, tested by vitest.

A widget on known parts needs nothing more. A new service, or a new part of one, is:

1. Its read and its data in `crates/api/src/services/<service>.rs`, one field per part, and its route in the group
   `Services` of `crates/api/src/services.rs`.
2. Its variant of `Declared`, with what its declaration gives it, in `Declared::of` and the other `match`es rustc then
   lists, and its `ServicesState::origin`.
3. Its contract and its `impl Card` in `crates/server/src/services/<service>.rs`. The contract is `#[server(none)]`
   and `pub(super)`, with its groups, its schemes and the types its calls answer, which the trait's `Client` names.
   `Card` (`crates/server/src/services/card.rs`) is how the module reads its API, and nothing else: its `Read` and
   its `Data`, its `NAME`, the `Options` its declaration gives a load (`options`, `None` for another service's widget),
   its `client`, its key sent by `client::key` or `client::bearer`, which `Cards<C>` calls once per service, and its
   `load`, each part read with that one client.
   A key that goes in `Authorization` in a form of its own, as Beszel's raw token and Jellyfin's `MediaBrowser
Token="..."`, goes through `Service::authorization`: quoll's header schemes leave that header to its `Bearer` and
   `Basic`. An image it names is a variant of `Image`, relayed by `GET /services/images/{widget}/{id}`. The service is
   a `Cards<Service>` field of `ServicesState`, built in its `new` by `Cards::new`, which keeps its cards in
   quoll-cache, resolves the service, builds the client, and logs a failed load once, with its `NAME` and the read.
   Its fan-outs, a call per item, go through the load's `FanOut`, never `try_join_all` alone.
4. Its route in `crates/server/src/services/routes.rs`, one line: `self.services.<service>.get(&widget, read)`.
5. Its read in `web/src/modules/widgets/api/services-queries.ts`, on orval's options.
6. A test in `crates/server/tests/widgets/`, against its service faked on port 0.
