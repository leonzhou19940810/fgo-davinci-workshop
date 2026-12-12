import { StatusBarView } from "./StatusBarView";
import type { StatusBarProps } from "./statusBarTypes";
import { useStatusBar } from "./useStatusBar";

export function StatusBar(props: StatusBarProps) {
  const model = useStatusBar(props);
  return <StatusBarView {...model} />;
}
