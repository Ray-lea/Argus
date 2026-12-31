# Connections

The Connections page lists TCP and UDP endpoints and their owning processes, with exact port search, status and protocol filters, IPv4 TCP disconnection, and grouping by app.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/connections-en-dark.png">
<img src="../../docs/images/guide/connections-en-light.png" alt="Connections page: each row shows the owning process, PID, protocol, local address and port, remote address and port, and state, sorted by local port, with listening ports and UDP endpoints at the top followed by established TCP connections for Microsoft Edge, Visual Studio Code, and QQ">
</picture>

Connections support notes and pinning; see [Notes and pinning](README.md#notes-and-pinning). For copying list rows, see [Copying](processes.md#copying); for text-column sorting rules, see [Sorting rules](processes.md#sorting-rules).

## Refresh and Search

While visible, Connections refreshes TCP and UDP endpoints and their owning processes every two seconds. Plain numbers match exact ports or PIDs, so `80` excludes port `8080`. Use `port:80` for ports starting with `80`. The numeric fields `pid:`, `lport:` (local port), and `rport:` (remote port) also match prefixes.

Plain text searches process names, addresses, and notes. Colons in IPv6 addresses are preserved. Use `name:`, `addr:`, `local:`, `remote:`, or `note:` to narrow the search. Addresses and ports are separate fields. Combine them with `local:127.0.0.1 lport:8080`.

The search box suggests fields and values for `proto:` and `state:`. Use `proto:tcp` for both IP versions or `proto:tcp4` and `proto:tcp6` for one version. UDP works the same way. All space-separated conditions must match. Use `|` to allow any matching group.

## Filtering Connections

Click ⌄ at the right edge of the **State** column header to choose **All**, **Listening**, or **Connected**. The **Protocol** column has its own filter for **All**, **TCP**, **TCPv6**, **UDP**, or **UDPv6**, which combines with the state filter. Active filter indicators work the same way as on the Services page; see [Filtering services](services.md#filtering-services).

## Going to Process and Disconnecting

Click a connection or app group to select it and click again to deselect. Double-click a connection to jump to its owning process. The Connections page supports closing IPv4 TCP connections.

## Hiding Entries Without an Owning Process

The **Hide system processes** button on the Connections page works like the one on the Processes page; see [Hiding system processes](processes.md#hiding-system-processes). When enabled, the Connections page also hides PID 0 entries that have no owning process.

These entries typically appear during the TCP `TimeWait` state after a connection closes while the protocol stack waits to reclaim it; for UDP, PID 0 means Windows did not report an owner. They have no user process to inspect or end. Entries with other PIDs whose identity is temporarily unavailable remain visible.

## Grouping by App

The Connections page defaults to **List** view. Switching to **Apps** groups connections by executable path, falling back to filename when the path is unavailable. Entries with no owning process and entries whose owning process has exited are grouped separately.

Each group row displays the app name and connection count. Click the arrow, double-click the group row, press Enter, or use ← and → to expand or collapse it. Apps with only a single connection are shown directly as that connection.

Filtering and sorting apply before grouping, and searching automatically expands matching groups. The selected view and manually expanded groups are preserved across restarts.

When all connections in a group belong to the same process, the group row's context menu lets you jump to or end that process. Notes and pins apply to individual connections.
