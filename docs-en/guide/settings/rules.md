# Rules

Rules automatically set process priority or Efficiency mode when a program starts. This page describes how to create rules in the **Rules** section on the Settings page, what each rule contains, how matching works, and how execution results are reported.

Enter a program name at the top of the section (for example, `chrome.exe`) and click **Add** to create a rule. You can also right-click a process in the process list and choose **Advanced → Add rule** to create one prefilled with that process's priority and Efficiency mode.

Each rule includes:

- **Program name**: Case-insensitive; applies to all processes with the same executable name. While the program is running, its icon appears beside the rule.
- **Priority**: Keep priority, or one of Realtime, High, Above normal, Normal, Below normal, or Low.
- **Efficiency mode**: Keep efficiency mode, On, or Off.
- **Enable switch**: Controls whether the rule is applied. Disabling a rule keeps its configuration saved.

Saved rules apply immediately to matching running processes, and apply again whenever the program starts later. Rules run on a background thread and keep working while Argus is hidden in the tray; during slow requests, Argus retains the latest process list.

Rules match by executable filename. When multiple applications share the same host executable or different install paths contain an executable with the same name, Argus notes the broader scope of the rule.

Beneath each rule, Argus reports how many processes succeeded, were denied access, or failed to apply; counts reset when rules are saved or when the permission source changes. Existing processes are rechecked after the privileged service is installed, stopped, or restarted.

If a reply is lost after a request is sent, Argus does not repeat the operation automatically; check the service status and save the rules again to retry.
