# AI access

This page describes the **AI access** section on the Settings page: allowing local AI clients to query Argus read-only over MCP, adding Argus to a client (either by letting the AI client configure itself or manually), what data can and cannot be queried, and messages returned when a query cannot be answered.

## Switch and status

**Allow AI clients** is off by default. When turned on, Argus creates a local named pipe accessible only to the current Windows user for AI clients to query; turning it off removes the pipe immediately. The pipe does not accept connections from other computers.

AI clients can only read data—they cannot end processes or change services, startup items, or settings. Process and performance readings come from the latest sample, history tools query saved records, and service and startup tools read the current list on demand. Queries never trigger extra sampling in Argus.

When off, the access status and setup cards below collapse, expanding once turned on. The **Access status** card shows whether the switch is active, along with the time of the last query since Argus started and which client made it. If the pipe cannot be created, the card shows the error code; turn the switch off and on again to retry.

## Adding Argus to an AI client

AI clients launch `argus.exe --mcp` over stdio. That process shows no window, requests no administrator permissions, communicates with the client over standard input and output, and queries the running Argus instance. Argus must stay running during queries and can remain in the system tray.

For AI clients that can run commands or edit files (such as coding assistants), let the client configure itself:

1. In the **AI access** section on the Settings page, turn on **Allow AI clients**.
2. Click **Copy instruction** on the **Let the AI client set it up** card and send it to the AI client. The instruction specifies the server name `argus`, stdio transport, program path, and arguments, asking the client to update its own MCP configuration.
3. Reload MCP servers according to the client's instructions.

If the client cannot edit its own configuration, add Argus manually:

1. In the **AI access** section on the Settings page, turn on **Allow AI clients**.
2. Click **Copy configuration** on the **Client setup** card and merge the snippet into the AI client's MCP configuration file. If the client asks for a command only, click **Copy command**.
3. Restart the AI client or reload its MCP servers.

The copied configuration looks like the example below; use the exact program path shown on the card:

```json
{
  "mcpServers": {
    "argus": {
      "command": "C:\\Program Files\\Argus\\argus.exe",
      "args": ["--mcp"]
    }
  }
}
```

For the portable version, the path points to the executable's current location (copy the configuration again if you move the program); administrator startup and [Task Manager replacement](task-manager.md) automatically point to the corresponding main executable path.

## What can be queried

AI clients can call the following tools:

| Tool | Contents |
| --- | --- |
| `get_overview` | Current readings for CPU, memory, disks, network adapters, GPUs, NPUs, and battery, plus process counts, possible resource leaks, and the available history time range |
| `list_processes` | Processes sorted by CPU, memory, disk, network, GPU, or NPU usage, with optional name filtering or grouping by program |
| `get_process` | A single process's path, publisher, version, and digital signature, parent and child processes, taskbar window titles, resource usage, and whether it is elevated, suspended, or in Efficiency mode |
| `list_history_metrics` | Which readings were recorded during a time range |
| `get_history_series` | Averages and peaks for up to 8 readings or one named adapter's receive and send rates, up to 200 points |
| `find_history_events` | Time spans in history with elevated CPU, memory, GPU, NPU, disk, or network usage or CPU temperature, along with the busiest programs |
| `get_history_processes` | Per-process average or peak CPU, peak memory, total disk and network traffic, and average GPU and NPU usage over a time range |
| `get_process_history` | How one process's CPU, memory, disk, network, GPU, or NPU usage changed over a time range, up to 200 points, including processes that have ended |
| `get_history_moment` | System readings and the highest-CPU processes recorded at a specific moment |
| `list_services` | Status, startup type, and PID of Windows services, with optional status or name filtering |
| `list_startup_items` | Startup items' name, publisher, location, enabled state, whether administrator permission is required to change them, and program path |

History tools read the records stored under [Data and history](data.md). Even after turning off **Record history**, previously saved records remain queryable.

`get_process_history` covers only processes saved in history. Each frame keeps about 20 busy processes by default, so less active processes may have gaps or no data. In **Settings → Data and history**, set **Processes per frame** to about 40 or all active processes to retain more. The change applies to future frames.

To see one network adapter's receive and send rates, call `get_history_series` with `{"adapter":"Wi-Fi"}`. Use the exact `label` from `list_history_metrics` for the same time range. The result includes the adapter name and both series in bytes per second.

If several adapters share a name, or the selected range recorded only one of the receive and send rates, pass the metric keys you need in `keys` instead of `adapter`. Each adapter keeps its keys when renamed. You can request up to eight keys at once.

When Argus runs as administrator, responses include data readable with those permissions, such as scheduled tasks hidden from standard users.

## Data excluded from AI access

The following data is never exposed through AI access:

- Process command lines and user account names.
- Network connections, IP addresses, and MAC addresses.
- Hardware serial numbers, as well as disk SMART attributes and health logs. System overview still provides disk model, capacity, volumes, and media type.
- Open process handles and file locks. Overview and process responses include handle counts only.
- Command-line arguments and logon accounts of services and startup items.

Paths replace the current user's folders with environment variables, such as `%LOCALAPPDATA%\Microsoft\OneDrive\OneDrive.exe`. Other users' profile folders appear as `<user>`, and server names or addresses in network share paths appear as `<host>`. Process, service, and startup item names and paths can still reveal installed software. Because AI clients may send query results to their model provider, review the client's privacy policy before turning this on.

## Messages when queries fail

When `argus.exe --mcp` cannot obtain a response from Argus, it returns one of the following English messages to the AI client:

| Message | Cause | Action |
| --- | --- | --- |
| `Argus is not running.` | Argus is not running | Launch Argus |
| `AI access is turned off in Argus.` | **Allow AI clients** is off | Turn it on in Settings |
| `Argus is busy answering another request.` | Argus is currently answering another client | Retry shortly |
| `Argus did not answer: it answers only programs of the same Windows user that are not sandboxed.` | The AI client is running as a different Windows user, or inside a sandbox or low-integrity level | Launch the AI client outside the sandbox under the same Windows account as Argus |
| `Argus answered in a form this program cannot read.` | After an update, the running Argus instance and `argus.exe` are different versions | Restart Argus |
| `Argus has not taken its first sample yet.` | Argus has just started | Retry shortly |

During an Argus update, the installer ends running bridge processes before replacing `argus.exe`. A bridge process that the AI client restarts in the meantime writes `argus --mcp: Argus is being updated; connect again once the update is done` to standard error and exits immediately, without holding the program file being replaced. Once the update finishes, reconnect from the AI client.
