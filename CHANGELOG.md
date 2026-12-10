# Changelog

All notable changes to Hangar are written in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Hangar uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Hangar serves its features as MCP tools at `/mcp`, over streamable HTTP, so that an agent such as Claude Code operates
  the host: 36 tools of the store, the editor, `hangar.yml`, Docker, compose, the swarm, the jobs, the backups, the
  notifications and the self-update, reads and writes. A tool call goes to its route with the caller's credential, the
  session cookie for now, and a call from another origin than `HANGAR_URL`'s is refused. Left out are signing in,
  `.env.global`, the swarm's join tokens, saving `hangar.yml`, joining or creating a swarm, the widgets, and the page's
  own streams. `/mcp` is always on (#312).
- A user's token signs in as `Authorization: Bearer <token>`, over HTTP and over `/mcp`, on every route a session
  reaches but `/api/auth/session`: `hangar.yml` holds its SHA-256, a user's `tokenHash`, 64 hexadecimal digits, so
  that removing it or the user refuses the token once Hangar reads the file again, unless the same edit leaves a
  mistake among the users, whose last whole list then stands until the file is fixed. A `tokenHash` malformed, or
  another user's, refuses the users' list as a wrong user does. A token that is no user's is a 401
  `auth.unknown_token`. The session cookie works as before (#313).
- A user's token hash can come from Hangar's environment, as the password hash does: `<NAME>_TOKEN_HASH`, or a Docker
  secret that `<NAME>_TOKEN_HASH_FILE` names, for a user with no `tokenHash` in `hangar.yml`, which wins over it. Both
  are read once, when Hangar starts. The password hash's rules hold: the variable and its `_FILE` both set, a value
  that is no SHA-256 in hexadecimal, a file that cannot be read, or two users whose names give the same variable, sign
  nobody in, and the log names the variable. So does a token hash of the environment that another user has too, in
  `hangar.yml` or the environment (#325).
- `hangar user token` prints a new token, `hgr_` and 32 random bytes, once, and its SHA-256, the `tokenHash` to put
  under a user in `hangar.yml`. Getting started gains a section "Agents (MCP)": how to give the token to Claude Code,
  with `claude mcp add` or `.mcp.json`, what a reverse proxy, an authenticating one included, lets through to `/mcp`,
  and why the password hashes then stay out of `hangar.yml` (#314).
- The logs of a container, `GET /api/docker/apps/{project}/containers/{container}/logs`, and of a service,
  `GET /api/docker/swarm/stacks/{stack}/services/{service}/logs`, take a `tail` query, as `docker logs --tail`: the
  last N lines, of each task for a service, then each new one. It goes from 1 to 200, and is 200 when none, as before.
  Any other value is a 400, never sent to Docker. The tools `docker_logs` and `swarm_service_logs` take it as an
  argument, so that an agent reads the newest lines of a log rather than the oldest of the 200. The page sends none
  (#315).
- `/mcp`'s `initialize` tells an agent what Hangar is in its `instructions`, the contract's description, also the
  OpenAPI document's: the apps, the store and `hangar.yml`, the batches of `compose_run`, whose outcome is read from
  `compose_batches`, and the token sent as `Authorization: Bearer` (#316).
- **Update Hangar** waits for the update in a toast with a spinner, and reloads the page by itself once the new Hangar
  answers, which then says Hangar was updated. It says when Hangar is up to date and nothing restarted, when the update
  failed and Hangar runs as before, and, when the update has not ended after a minute, that it has not, with a Reload.
  `GET /api/self-update` gains `run` in both of its states: how the last update ended, by its relay's exit code, and
  whether it created the server that answers (#270).
- A user's password hash can come from a Docker secret: `<NAME>_PASSWORD_HASH_FILE` names the file that holds it, as
  `/run/secrets/ana_password_hash`, beside `<NAME>_PASSWORD_HASH`, as the official images read `POSTGRES_PASSWORD_FILE`.
  The file is read once, when Hangar starts, so Hangar is restarted after it changes, and the whitespace around the
  hash is left out. The hash then stays out of `.env` and out of `docker inspect`, and needs no quoting. An empty file
  is not set. A file that cannot be read, is no regular file or is larger than 4 KiB, or holds no hash, or both
  variables set, sign nobody in, as a wrong hash does, and the log names the variable and the file, never the hash.
  The `compose.yml` example shows it in a commented `secrets:` block (#237).
- `HANGAR_SECRET`, `HANGAR_OIDC_CLIENT_SECRET`, `GITHUB_TOKEN` and `FINNHUB_API_KEY` can come from Docker secrets too,
  each through its `_FILE`, as `HANGAR_SECRET_FILE=/run/secrets/hangar_secret`, by the rules of the hashes' files: read
  once, when Hangar starts, the whitespace around the value left out, an empty file not set. A file that cannot be
  read, is no regular file or is larger than 4 KiB, an empty `HANGAR_SECRET_FILE`, or a variable set beside its
  `_FILE`, stops the server, as any bad setting does, and the log names the `_FILE` variable and the file, never the
  value. A value read from a file is not in Hangar's environment, so a stack that interpolates it from there needs it
  in `.env.global`. The `compose.yml` example shows `HANGAR_SECRET_FILE` in its commented `secrets:` block (#286).

- `POST /api/follow`, the route `follow` of the group `Changes` (`changesFollow` in the page), streams the changes of
  what a page shows: the containers, the images, the overview and the compose batches, the swarm when asked, and the
  cards named in its body. Each event says which value to read again, and whether its route fails. A card or the
  swarm it follows is loaded and reloaded while the stream lasts, whatever its state, and no longer once it closes. A
  body names 100 cards at most, and a card named twice is followed once. Each tab of the page opens one (#280, #281).
- A small **Disconnected** mark shows beside a value whose source fails, while the server's reloads of it fail: on a
  widget's card, the dashboard's Docker card, `/apps`, an app's page and `/cluster`. The page keeps the last value
  beside it, and the mark goes at the first reload that succeeds (#281).

### Changed

- A page opens whole, with no flash: a link keeps the page it leaves on screen until the new page's reads are in, as
  Hangar 1.x did, then shows it with what it read. Past one second, the new page's place shows one still grey bar,
  with no spinner and no words; a part that waits inside a page already shown, as a stack's tasks, shows the same bar
  past the same second, and the file shown in the app editor dims past it while the next one is read. A read that
  fails no longer holds the page: the page shows, and the card says why, with its Retry. The dashboard waits for its
  placements, and each widget still shows its own bar at once. The editor of an app's files and the Environment and
  Configuration tabs of `/settings` open on their files read anew at each opening, never on a copy of an earlier
  visit, and only once the link is followed, not on its hover. The tabs of `/settings` stay mounted, so that what is
  typed in one is kept when another is opened (#356).
- The editor of a new app, of an app's files and of `hangar.yml` shows at once, with no box held 300 ms: CodeMirror
  loads with the code of the routes that edit a file, `/store/new`, `/store/$id/edit` and `/settings`, on a link's
  hover and before the page renders, rather than once the editor renders (#343).
- `/store` starts the read of its apps, by the filters of its URL, from its route's loader: on a link's hover, on a full
  load before the page's code has come, and as a filter changes, rather than once the page renders (#333).
- The editor of an app's files, `/store/$id/edit`, starts the read of the app as Docker runs it from its route's loader,
  on a link's hover and before the page renders, rather than once the page renders: its services panel and the marks
  at the end of `compose.yml`'s lines come with the page. Its files are still read by the page alone (#345).
- The sign-in page, `/login`, starts the read of its sign-in options from its route's loader, on a full load before the
  page's code has come and as the session's guard sends a page to it, rather than once the page renders: the identity
  provider's button may come sooner (#346).
- The bell's list of notifications starts from the frame's loader, before the frame renders, on a full load and after
  the sign-in, rather than once the bell renders (#347).
- An app's page, `/apps/$project`, starts the read of its backups from its route's loader as it is opened, rather than
  once its card renders. A link's hover still does not read them, as their read lists a folder on the disk (#334).
- The 15 reads a follow stream tells a page to read again, `GET /api/docker/apps`, `/api/docker/apps/{project}`,
  `/api/docker/overview`, `/api/docker/compose`, `/api/docker/swarm` and the cards of `/api/services/<service>/{widget}`,
  answer `{ value, versions }`: their value as before, and the version of each value they were built from, a hash of its
  content. Each event of `POST /api/follow` carries the `version` of the value a read is served, `null` while the server
  serves none. The page reads `value`, and reads a value again only when its version differs from the one told
  (#297, #281).
- Hangar is built on quoll v0.17.0, and `cargo quoll` is installed at that tag (#280, #297, #364). An event of
  `POST /api/follow` is `failing` only while its route fails, the server serving no value of it: a reload that fails
  while a value is still served is told nothing, as a card or the swarm through its service's outage. The containers
  are `failing` too while the store's apps cannot be read, and are not told for a change to an app that is not
  installed. The images are never `failing`, as `GET /api/docker/apps` does not fail on them: they are told as it
  reads them, with no digest while they cannot be read (#297).
- The store's apps stay current while `hangar.yml` is not whole: an install or an uninstall while it is being written,
  or missing from a cloned store, is listed at once, with the last whole `hangar.yml`'s categories, or none before any.
  An invalid `hangar.yml` that follows a missing or empty one keeps the apps last listed, as it does after a whole one.
  `hangar.yml` is read by one value, which the apps read again at each load, so the apps never go back to an older
  `hangar.yml`, and a hand edit that the apps see reaches the crons of the backups too. The swarm's version covers the
  stacks it marks manageable, so installing an app that can run in the swarm tells `/cluster`. A followed read made of
  several values answers when the stream tells it, and reads only the values it is made of: `/api/docker/swarm` lists
  the swarm's version alone and reads no containers, a worker's swarm read, or one outside a swarm, does not wait for
  the store's apps, and the images' first state is told at once. An image check that finds the same digests tells nothing. A card's event names its read, beside its service
  and widget (#297).
- A card whose reloads fail is tried again within 10 minutes at most, rather than within its `ttl`. The containers, the
  images or the overview, when their first load fails, are tried again by quoll-cache until one succeeds, and each
  failure is logged at warn. So is a file of the store with no whole value yet, as a `hangar.yml` missing from a cloned
  store, its retries spaced up to 10 minutes (#280).
- The apps' pages show at once what they know before their reads answer: an app's name, its actions and its stat
  cards, and the list's stat cards and selection line, each figure a dash until it comes. Only an app's services and
  the table of the apps keep a placeholder, and the backups none, so nothing above them moves as the reads answer. The
  CPU, memory, network and disk columns of the containers keep their width, so a stats frame no longer moves the
  table, and the filters of the list keep theirs. Both pages start their reads as their link is hovered, and on a full
  load before their code has come (#291).
- The Docker card no longer shows the images' size, only how many no container uses, and `GET /api/docker/overview`
  no longer returns `images.size`. The server no longer asks the daemon's disk usage, which walked every volume and
  could wake the host's disks. It counts the images, containers and volumes from their lists instead (#256).
- The pages read Docker once per load rather than twice. A read of less than 15 seconds is taken as it is by the page
  that shows it, rather than read again: a page seen again within 15 seconds reads nothing again, while a change saved
  is still read at once (#261).
- The server loads what it keeps of Docker at its start and keeps it warm, each value never older than its fresh: a
  minute for the apps and five for the overview. A page never waits on the daemon, at the start or after a quiet spell
  (#264). The Docker pages read their routes again at once after Hangar's own commands: the end of a compose batch, an
  install, an uninstall, a save of `hangar.yml` or of a compose file, the end of a store sync (#265), and as the
  follow stream says a value changed, below (#281).
- The pages no longer show pulsing grey skeletons while they read. A page that waits for its first read, `/`, `/apps`,
  an app's page, `/store` and `/cluster`, keeps its place empty and transparent, and past 600 ms a loader shows, saying
  what is read (#268). So do the parts of `/settings` and of the app editor, which are made only of parts: the settings
  cards, and the editor's file list, its box and its services panel. A part that waits inside a page already shown, on
  an action, shows its loader at once, as Hangar 1.x did: a stack's tasks and the swarm's join tokens (#351). What a
  page shows, read now or already, comes in at once, with no fade (#305). A widget keeps its frame and its title while
  it reads, with one still grey bar, as Hangar 1.x did but with no pulse and no spinner (#351), and shows its content at
  once (#268).
- The logs of the server and of `hangar` show `REDACTED` in place of the credentials of a URL, a sensitive value and a
  `Bearer` token: they write through quoll's `Scrubbed`. A panic is written to the logs too, rather than to stderr as it
  is (#275).
- The server keeps what it reads of Docker in quoll-cache rather than in a cache of its own. It loads the containers,
  the images, the overview and the swarm at its start, and tries the first three again when their first load fails, 2
  seconds later, doubled up to their fresh, until one is kept. The swarm is then no longer read every minute with no
  page: only by the reads of `/cluster` and on the daemon's events, and `/cluster` shows its last view at once after a
  quiet spell, read again behind it, with the disconnected mark while the daemon fails (#281). An uninstall
  asks the daemon for the services of the app's stack before it decides whether to remove it, within the client's
  deadline of 30 seconds: when the daemon fails or does not answer in time, it removes none, and notifies that the stack
  may be left when the app ships a `compose.swarm.yml`. A page waits 5 seconds at most for the images to show the
  updates an app is due. A daemon that hangs holds a compose batch or an update 5 seconds per app at most before it goes
  on. A daemon that fails is asked again after 2 seconds, doubled up to a minute for the apps and up to five for the
  overview, rather than one, and each failure is logged at warn with `retry_in`, the time until it is asked again, and
  the name of the value (#276).
- A widget's card is kept by quoll-cache, one cache per service, by the widget's declaration and the card's read. A
  card read once is served at once until the server restarts, even while its service does not answer: no more error
  45 minutes after its last good answer. Within the widget's `ttl` it is served as it is; past it, a read gets it at
  once and reads the service again behind it, and a failed read is tried again no sooner than 2 seconds later, then
  after twice as long at each failure, up to the `ttl`. Nothing calls a service while no page reads its card. A server
  keeps 1,000 cards at most per service. A call of a card that fails fails the card, which keeps its last answer whole,
  rather than leave out what it did not get: a GitHub outage no longer empties the releases card, nor a Forgejo or
  Finnhub one leaves repositories, runs or profiles out of theirs. Only what a service says it has not, or withholds
  from the key, is left out: a repository, an owner, runs or a symbol of a card that answers 404, 403 or 451, a symbol
  Finnhub does not know, and a part of a symbol Finnhub's plan refuses, its quote, its profile or its closes. A service
  that refuses every item of a card, a token whose scope is too narrow or a limit, fails it, as GitHub's rate limit, a
  429 or a 403 that says so, and a 401 do; Finnhub's refused closes give no curve on every symbol, as on the free plan,
  and its refused profiles no name, the quotes still shown.
  A card reads its service in one load, and no call is shared between cards any more: two cards that name one
  service, repository or symbol each call it, and a changed one is read anew at its next read. Each service keeps
  one client, its connections shared by every card and image of it, and a changed address or key builds another
  (#277, #285).
- The server reads `hangar.yml`, its users, `.env.global` and the store's apps once, and again each time they change,
  for the dashboard's cards and placements, the store's pages, the Environment tab, the image check, Docker's pages and
  the swarm. It watches the data directory, so that a change made outside it, by the CLI's `hangar store install`, git,
  or an editor over SSH, is seen within moments, and a backup's `schedule` edited by hand starts its cron, as a save
  does; its own writes are read at once. Every reader takes what the server keeps, sign-in and the sessions, the masking
  of compose's and a deploy's output, a backup, a compose batch, the update of the apps, an install and an uninstall
  included: no request and no call reads the files once a value of each is kept, a token refused neither; while
  none is, as for a `hangar.yml` broken at the start or a `.env.global` not there in a store cloned before Hangar
  started, each read tries the file again. A change the watcher misses, as a write through another mount of the data
  directory than Hangar's, or one made while the watcher did not start, which the log says, is read at the next save,
  store sync or restart: sync the store to revoke a token or a user at once. A file is read whole or not at all: while
  it is not there, empty or does not parse, as git leaves `hangar.yml` in a pull and an editor as it saves, the last
  whole one stands for every reader. A store cloned with no `hangar.yml` still lists its apps, and an app whose
  `compose.yml` does not read is left out, as before, the others shown. A pull no longer signs everyone out, drops the
  crons of the backups, makes a backup due then fail as undeclared, nor lets a batch print a secret of `.env.global`
  unmasked. A mistake among the users no longer signs everyone out once a whole list was read: the last whole list
  stands until the file is fixed, a user removed in the same edit included. Docker's stats follow an app linked or
  unlinked by hand. A key saved in **Settings → Environment** is used from the card's next load, as a kept card is
  served for its `ttl`, and a user removed in **Settings → Configuration** is signed out at their next request; the
  Configuration tab still shows the file as it is written. Each change that finds a file not read whole logs one
  warning, whether or not its last whole value stands: a store cloned outside Hangar logs one for `.env.global` at
  each change until a sync or a deploy writes it, and Hangar's own first sync can log up to three, for `hangar.yml`,
  its users and `.env.global`, while git checks the files out (#277, #324, #327).

- The Docker pages, the swarm and the dashboard's cards are read again as they change: each tab follows one stream,
  `POST /api/follow`, which says when the server's value of what the page shows changed, and the page reads it then,
  from the server's memory. A change made outside Hangar shows on the Docker pages as soon as the server has loaded it,
  a batch started from another tab as it starts, and an open dashboard shows a card's new value as soon as the server
  has it, a card shown being read again before its `ttl` runs out. The swarm is no longer read on a timer by the page:
  the server reads it every 9 seconds while `/cluster` is open, and an open stack's tasks are still read every 10
  seconds. The stream is closed while the tab is hidden, so nothing calls a widget's API while no visible tab shows its
  card. The page compares the version each event tells with the version its read holds, and reads again only what
  differs: it reads each value once per load, and no change is lost, even one that comes while a read of it runs. A
  stream lost connects again a second later, doubled up to 30 seconds, with no notice, and once back, as once a tab is
  shown again or the network is back, the page reads again only what changed meanwhile: TanStack's own reads again on a
  focus or a reconnect are off for the values the stream follows. A page whose read failed while Hangar restarted reads
  it again once the stream is back, with no Retry. A session that expired while the stream was open goes to the sign-in
  page (#281).

### Removed

- **Breaking for API clients:** `GET /api/docker/changes` and its `DockerChange` are removed, and the "Reconnecting"
  notice of the Docker pages with them (#265). A tab opened before the update fails to reconnect to it until it is
  reloaded.
- The Arcane widget, `arcane-general-stats`, and its route, `GET /api/services/arcane/{widget}` (#256). **Before you
  update**, remove every `arcane-general-stats` widget from the store's `hangar.yml`. Hangar now refuses a
  `hangar.yml` that still declares one, as an unknown widget type, and refuses it as a whole: the dashboard and the
  scheduled backups stop until the widget is removed. Signing in still works, as the users are read apart.

### Fixed

- Back on a page after more than 5 minutes away, as the dashboard, the apps or the store, it shows what it last read at
  once, then reads again in the background, as it did under 5 minutes. It showed its skeletons again. Every page now
  keeps its reads until the page is reloaded (#253, #255).
- With a trackpad or a mouse as the main pointer, the page no longer bounces when a scroll reaches its top or its
  bottom, navbar included. A touch screen as the main pointer keeps its bounce and its pull-to-refresh, and the
  horizontal swipe still goes back and forward. The notifications list no longer scrolls the page behind it at its ends
  (#271).
- The Forgejo card lists every repository of a Forgejo that caps its pages below 50, with `MAX_RESPONSE_ITEMS`: it
  read a short page as the last, and left out the rest. A listing now ends on an empty page, and fails the card past
  1,000 pages rather than read on for ever, or at once on a page that starts as the one before it, as from a proxy
  that ignores the page asked (#277).
- The editor page and the config editor no longer flash on a slow link. The editor page shows its whole frame at once:
  the app's name as its title, once the store's apps were read, the files, the services, `compose.yml`, the editor's
  box and a disabled Save. The file list and the file's text then fill in where they belong. While the editor's code
  loads, or another file is read, its box stays, with a loader past 600 ms, rather than a spinner that collapsed the
  page. The services panel waits in one row, and each service's mark shows `1/1 · — · —` until its figures come
  (#307).
- Switching files in the editor of an app's files, `/store/$id/edit`, no longer rebuilds the editor or shows an empty
  box. The page keeps one editor, and a file comes back as it was left, with its cursor, its scroll and its undo
  history. A file not opened yet is still read on the click. Until it comes, the file shown stays, out of the
  keyboard's reach, with Save disabled, and it dims past 600 ms (#352).
- A route that panics answers a 500, which a tool call over `/mcp` carries as its error, rather than closing the
  connection with no answer, or leaving an agent waiting forever. A stream that panics ends as for an item that fails
  (#364).

## [2.1.0] - 2026-11-29

### Added

- An app's page links to its editor, beside its compose buttons (#248).

### Changed

- The navbar stays at the top as the page scrolls, at every width, with its search, its palette, the bell and the
  menus (#243).
- The search palette's keys on an app go to Hangar's own pages first: Enter goes to its page, Ctrl+Enter (⌘↵) to its
  editor, and Ctrl+Shift+Enter (⌘⇧↵) opens the app at its URL in a new tab. Enter opened it before (#249).

### Fixed

- The search palette's first opening is as quick as the next ones, its apps shown at once. It took about 300 ms more,
  even with its code loaded, as React held the palette back once it had shown nothing in its place, then waited for
  the apps. They are now read with the palette's preload, and again at each opening (#246).
- The dashboard shows its widgets in their columns again, three from `xl` and two from `md`. 2.0.0 stacked them in
  one at every width (#240).
- The dashboard no longer flashes a block across the page as it loads: until its columns come, the place they take is
  in the background's colour. Each card keeps its own skeleton (#241).
- The navbar's search field no longer flashes as a page with a search opens: its background switches in one frame,
  with its opacity, instead of fading out at full opacity (#241).

## [2.0.0] - 2026-11-29

Hangar 2.0 runs a new server, written in Rust, in place of the Waku version of 1.x. It works on the same data
directory, the same store, the same `.env.global` and the same backups.

### Upgrading from 1.x

[Upgrading from 1.x](docs/upgrading.md) gives the steps. What you must change:

- **The users are in `hangar.yml`.** There is no sign-up page and no account in a database: list the users under
  `users` in the store's `hangar.yml`. Each signs in with a password whose hash `hangar user hash` prints, set in
  Hangar's `.env` as `<NAME>_PASSWORD_HASH`, single-quoted as compose reads each `$`, or in `hangar.yml` as
  `passwordHash` ([the users](docs/upgrading.md#the-users)). 1.x's account is not carried over.
- **Two variables are renamed, one is gone.** `BETTER_AUTH_URL` is now `HANGAR_URL`, the URL you open Hangar at, an
  origin alone with no path: `https://hangar.example.com`. It must be the address the browser shows: a sign-in or a
  change sent from another origin is refused. `BETTER_AUTH_SECRET` is now `HANGAR_SECRET`, of 32 bytes at least. Both
  are required: Hangar does not start without them. `HANGAR_DB_HOST` is gone.
- **Hangar's `compose.yml` changes.** Set the image's new tag if you pin one (`ghcr.io/4thlabs/hangar:2.0.0`),
  replace the two `BETTER_AUTH_*` lines, remove a `HANGAR_DB_HOST` line if you set one, pass each user's hash under
  `environment:`, and set `stop_grace_period: 2m`. A healthcheck of your own on `/login` moves to `/api/health`.
- **Change `.env` and `compose.yml` before you pull 2.0.** Do not upgrade with 1.x's **Mettre à jour Hangar**
  button: 2.0 refuses to start without `HANGAR_URL` and `HANGAR_SECRET`.
- **Some things start empty.** 2.0 does not read `hangar.db`: the notifications of 1.x, its job history and its
  sessions are not carried over, and everyone signs in again. Keep the file until 2.0 runs as you want, to go back to
  1.x if needed.
- **The page is in English only**, and the terminals are not in 2.0 yet (#182).

### Added

- Sign in through an OpenID Connect provider, set with the `HANGAR_OIDC_*` variables. Only a user that `hangar.yml`
  lists is signed in (#170).
- `hangar user hash` asks a password twice and prints its argon2id hash (#170).
- A user's password hash can stay out of the store, in Hangar's environment as `<NAME>_PASSWORD_HASH`.
  `passwordHash` in `hangar.yml` overrides it (#228).
- The `hangar` CLI ships in the image, as `/usr/local/bin/hangar`, so `docker exec -it hangar hangar store up` runs
  it. Each release also attaches it as a static binary for the host, x86_64 and aarch64, with its checksum (#168).
- `hangar --version` prints the release's version, and the CLI says when `docker`, its compose plugin or `git` is
  missing (#168).
- `GET /api/health` answers that the server is up, and gives its version. The image's healthcheck uses it (#181).

### Changed

- The image runs the Rust server, with no Node.js and no database. It still listens on port `3010`, and still
  ships `docker`, its compose plugin and `git` (#181).
- A session is a signed cookie. It is `Secure` over `https` only, and ends when the user's password hash changes.
  Failed sign-ins are limited, and the page says how long to wait (#170).
- The Apps pages follow Docker's events, so they show a change as it happens instead of reloading every 30 seconds
  (#174).
- The notifications are one list for every user, pushed to the page as they come instead of polled every 3 seconds.
  2.0 keeps the last 100, in `app-data/hangar/notifications.json` (#175).
- The job history is kept in memory: **Settings → Jobs** lists the last 50 runs since the server started (#176).
- The nightly update skips an app that another command holds, such as a backup, updates the others, and names the
  skipped apps in its notification. A skipped app is updated on a later run (#221).
- The dashboard's widgets are read only while someone looks at the dashboard, instead of every 30 seconds. Two cards
  that make the same call to a service share it (#178, #220).
- A widget's default `ttl` is now 30 minutes, where it was 60 seconds. The stock quotes follow it too, where 1.x kept a
  quote 30 seconds, a company a day and a curve an hour. While a service fails, a widget serves its last answer for 15
  minutes past its `ttl`, 45 minutes by default. Set `ttl: 60` on a widget in `hangar.yml` to get 1.x's freshness back
  (#220).
- The dashboard writes sizes in binary units, as the Apps and Cluster pages do: `700 MiB` in place of `700.0 MB`
  (#232).
- Hangar compresses its page's assets itself, so 1.x's `hangar-compress` Traefik middleware is no longer needed
  (#181).
- The search palette loads in the background once the page is up, so its first opening is quick (#230).
- A form shows the server's refusal under the field it names (#205).

### Removed

- The sign-up page, the account kept in a database, and the database itself, `hangar.db` (#170, #181).
- The French translation and the language switch: the page is in English only (#169).
- The host's terminal and the containers' shells, which come back with #182.
- The Node.js CLI, replaced by the `hangar` binary, with the same commands (#181).

### Fixed

- The app editor no longer drops unsaved files without a word. It asks before you leave it, and names them. A reload
  or a closed tab asks too (#145).
- A dashboard widget that fails while it renders shows its own error card, instead of taking the whole dashboard down
  (#150).

[unreleased]: https://github.com/4thlabs/hangar/compare/v2.1.0...HEAD
[2.1.0]: https://github.com/4thlabs/hangar/compare/v2.0.0...v2.1.0
[2.0.0]: https://github.com/4thlabs/hangar/compare/v1.2.2...v2.0.0
