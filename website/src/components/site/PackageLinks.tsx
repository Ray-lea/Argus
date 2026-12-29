"use client";
import { Fragment, useEffect, useState } from "react";
import { detectDevice } from "@/lib/device";
import type { Download } from "@/lib/site";
import { CopyButton } from "./CopyButton";
import { DownloadButton } from "./DownloadButton";

export function PackageLinks({
  x64,
  arm64,
  primary,
  action,
  started,
  copy,
  copied,
}: {
  x64: Download;
  arm64?: Download;
  primary: boolean;
  action: string;
  started: string;
  copy: string;
  copied: string;
}) {
  const [preferArm, setPreferArm] = useState(false);
  useEffect(() => {
    let live = true;
    if (arm64) detectDevice().then((device) => live && setPreferArm(device === "arm64"));
    return () => {
      live = false;
    };
  }, [arm64]);
  const files = !arm64 ? [x64] : preferArm ? [arm64, x64] : [x64, arm64];
  return files.map((file, index) => (
    <Fragment key={file.name}>
      <DownloadButton
        primary={primary && index === 0}
        className="package-get"
        href={file.url}
        started={started}
        extra={<span className="package-size figures">{(file.size / 1048576).toFixed(1)} MiB</span>}
      >
        {action}
        {arm64 && (file === arm64 ? " (ARM64)" : " (x64)")}
      </DownloadButton>
      <div className="package-file">
        <span className="figures">{file.name}</span>
        <a href={file.upstream} aria-label={"GitHub · " + file.name} referrerPolicy="no-referrer">
          GitHub ↗
        </a>
        <details data-disclose="">
          <summary>SHA-256</summary>
          <span className="package-hash">
            <code>{file.sha256}</code>
            <CopyButton text={file.sha256} label={copy} done={copied} />
          </span>
        </details>
      </div>
    </Fragment>
  ));
}
