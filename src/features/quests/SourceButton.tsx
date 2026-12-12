import { ExternalLinkIcon } from "@radix-ui/react-icons";
import { Button } from "@radix-ui/themes";
import { useState } from "react";
import { openExternalUrl } from "../../tauri";

export function SourceButton({ url, label }: { url: string; label: string }) {
  const [failed, setFailed] = useState(false);
  return <>
    <Button variant="ghost" size="1" onClick={() => {
      setFailed(false);
      void openExternalUrl(url).catch(() => setFailed(true));
    }}>{label}<ExternalLinkIcon /></Button>
    {failed && <span role="alert">无法打开网页</span>}
  </>;
}
