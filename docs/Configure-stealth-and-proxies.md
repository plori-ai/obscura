## Stealth mode

```bash
obscura fetch https://example.com --stealth
obscura serve --stealth
obscura scrape url1 url2 --stealth
obscura mcp --stealth
```

`--stealth` is a global flag, so it works before or after the subcommand and applies to `fetch`, `serve`, `scrape`, and `mcp`. In a `scrape` run each worker inherits it.

What `--stealth` changes:

- Uses the wreq HTTP client with browser-matching TLS fingerprints (ClientHello, ALPN, cipher order).
- Loads a tracker blocklist that drops requests to known analytics and fingerprinting endpoints.
- Bundles webpki roots instead of relying on the system store.

Requires a build that includes the stealth feature. Use a `-stealth` archive
with rendering or a `-no-render-stealth` archive without it. To build the
rendering variant yourself:

```bash
cargo build --release -p obscura-cli --bins --features render,stealth
```

Omit rendering with `cargo build --release -p obscura-cli --bins --no-default-features --features stealth`.

## What stealth handles

- Basic bot detection that checks TLS fingerprint or User-Agent.
- Sites that rely on third-party analytics being reachable.

## What stealth does not handle

- Cloudflare interactive challenges.
- Datadome and Akamai bot manager active challenges.
- CAPTCHAs.
- IP-based rate limiting (use proxies).
- **Passive TCP/IP stack fingerprinting.** Classifiers that inspect the raw SYN
  packet (tcp_options order, window size, window scaling, ip_id) can distinguish
  Linux from macOS even when the TLS and HTTP layers are identical, because those
  fields are set by the OS kernel, not by Obscura. The same binary on Linux
  (`tcp_options: "M1460,S,T,N,W10"`, window 64240) and macOS
  (`tcp_options: "M1460,N,W6,N,N,T,S,E,E"`, window 65535) produces a different
  passive fingerprint. Obscura operates in userspace and cannot override these
  kernel defaults. If TCP/IP passive detection is a concern, run Obscura on a host or VM
  with the required kernel, or route
  connections through a proxy whose TCP stack presents the desired profile.

## Proxies

HTTP proxy:

```bash
obscura fetch https://example.com --proxy http://proxy.example.com:8080
obscura serve --proxy http://proxy.example.com:8080
```

With auth:

```bash
obscura fetch https://example.com --proxy http://user:pass@proxy.example.com:8080
```

SOCKS5:

```bash
obscura fetch https://example.com --proxy socks5://proxy.example.com:1080
```

## Custom User-Agent

```bash
obscura fetch https://example.com --user-agent "Mozilla/5.0 (...) ..."
obscura serve --user-agent "Mozilla/5.0 (...) ..."
```

`--user-agent` replaces the User-Agent string in requests, in
`navigator.userAgent` and in `Browser.getVersion`. The client hints
(`Sec-CH-UA`, `navigator.userAgentData`) keep describing the engine, as in
Chrome with its `--user-agent` switch. The CDP methods
`Emulation.setUserAgentOverride` and `Network.setUserAgentOverride` also accept
`acceptLanguage`, `platform` and `userAgentMetadata`; without
`userAgentMetadata` the page reports no brands and requests carry no client
hints, as in Chrome.

## Browser identity, time zone and language

The engine reports what it is and where it runs, the same on every surface: the
page (`navigator`, `Intl`, `Date`, `screen`), the CDP answers
(`Browser.getVersion`, `/json/version`) and the request headers (`User-Agent`,
`Sec-CH-UA`, `Sec-CH-UA-Platform`, `Accept-Language`).

- User agent: the reduced Chrome format with the host operating system and the
  Chrome version whose behaviour the engine targets, for example
  `Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/152.0.0.0 Safari/537.36`.
- Brands: the list a Chromium build of that version reports, `Chromium` and
  the GREASE brand Chromium derives from the version; client hints go only to
  secure origins (https, loopback, `localhost`), as in Chrome.
- `navigator.platform`, `hardwareConcurrency` and `deviceMemory` come from the
  host, computed as Chrome computes them (CPUs in the process's affinity mask;
  physical memory rounded to a power of two between 2 and 32 GiB).
- Time zone: the host's (`TZ`, else the system zone). `OBSCURA_TIMEZONE`
  overrides it.
- Language: the host's locale (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`,
  falling back to `en-US`) for `navigator.language`, `Intl` and
  `Accept-Language`. `Emulation.setLocaleOverride` and the `acceptLanguage`
  parameter override it per page.
- `window.chrome` has the members Chrome gives an ordinary page;
  `chrome.loadTimes()` and `chrome.csi()` report the document's own timing.
- `navigator.plugins`, `navigator.mimeTypes` and `pdfViewerEnabled` report
  the HTML Standard's PDF viewer lists, as desktop Chrome does. Other
  capabilities the engine does not have are not reported: no media devices,
  no WebGPU. Permissions report a new
  Chrome profile's default states; `navigator.onLine` follows the host's
  network links.

`navigator.geolocation` has no position source. With
`OBSCURA_GEOLOCATION="lat,lon"` it reports that position; without it a request
fails with a permission error, as in a browser where the user did not allow
location access:

```bash
OBSCURA_GEOLOCATION="40.7128,-74.0060" obscura serve
```

## Combine

```bash
obscura serve \
  --stealth \
  --proxy http://user:pass@proxy.example.com:8080 \
  --user-agent "MyCrawler/1.0 (+https://example.com/bot)"
```
