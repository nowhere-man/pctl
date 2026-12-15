# proxyctl (pctl)

Manage Mihomo, subscriptions and proxy nodes from the terminal.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/nowhere-man/pctl/master/install.sh | sh
```

## Quick start

```sh
pctl sub add  # add a subscription
pctl start    # enable the system proxy
```

## Start, stop and status

| Command | Usage |
| --- | --- |
| `pctl start` | Start Mihomo and enable the system proxy |
| `pctl stop` | Disable the system proxy and stop Mihomo |
| `pctl restart` | Restart Mihomo and enable the system proxy |
| `pctl status` | Show the core, system proxy, subscription and node |
| `pctl logs` | Show the Mihomo log |

## Terminal proxy

```sh
pctl on     # set the proxy variables in this terminal
pctl off    # clear the proxy variables in this terminal
```

## Subscriptions

| Command | Usage |
| --- | --- |
| `pctl sub add` | Add a subscription by URL |
| `pctl sub list` | List subscriptions |
| `pctl sub use` | Pick the active subscription from a list |
| `pctl sub use <number>` | Make the numbered subscription active |
| `pctl sub update` | Refresh the active subscription |
| `pctl sub update <number>` | Refresh the numbered subscription |
| `pctl sub remove <number>` | Remove the numbered subscription |

## Node filter

```sh
pctl filter set 'name=KR|JP|TW'             # keep nodes whose name matches
pctl filter set 'type!=http|socks5'         # drop http and socks5 nodes
pctl filter set 'name=JP|KR && type!=http'  # combine clauses
pctl filter show                            # show the current filter
pctl filter clear                           # clear the filter
```

Clauses are joined with `&&` and must all match. Each clause is `name` or
`type` followed by `=`, `==` or `!=`, and a case-insensitive regex. `|` is
regex alternation, so it never acts as a boolean operator.

## Latency and node selection

| Command | Usage |
| --- | --- |
| `pctl test` | List nodes by latency, keep the current one |
| `pctl select` | Measure latency, then pick a node |
| `pctl auto` | Measure latency and switch to the fastest node |

## Version and updates

| Command | Usage |
| --- | --- |
| `pctl version` | Show the pctl version |
| `pctl update` | Update pctl |
| `pctl core version` | Show the Mihomo version |
| `pctl core check` | Check for a newer Mihomo |
| `pctl core install` | Install the latest stable Mihomo |
| `pctl core update` | Update Mihomo |

## GeoIP (optional)

```sh
pctl geoip download   # download the GeoIP database
pctl geoip update     # update the database
```

## Full command list

```text
pctl
├── start                 Start Mihomo and enable the system proxy
├── stop                  Disable the system proxy and stop Mihomo
├── restart               Restart Mihomo and enable the system proxy
├── status                Show the core, system proxy, subscription and node
├── logs                  Show the Mihomo log
├── on                    Enable the proxy in this terminal
├── off                   Clear the proxy in this terminal
├── sub                   Subscriptions
│   ├── add               Add a subscription by URL
│   ├── list              List subscriptions
│   ├── use [number]      Switch the active subscription
│   ├── update [number]   Refresh the active or numbered subscription
│   └── remove <number>   Remove the numbered subscription
├── filter                Node filter
│   ├── set <expression>  Set the filter expression
│   ├── show              Show the current filter
│   └── clear             Clear the filter
├── test                  List nodes by latency
├── select                Measure latency, then pick a node
├── auto                  Measure latency and switch to the fastest node
├── core                  Mihomo core
│   ├── version           Show the core version
│   ├── check             Check for a newer core
│   ├── install           Install the latest stable core
│   └── update            Update the core
├── geoip                 Optional GeoIP database
│   ├── download          Download the database
│   └── update            Update the database
├── version               Show the pctl version
└── update                Update pctl
```
