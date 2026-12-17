import { GearIcon } from "@radix-ui/react-icons";
import { IconButton } from "@radix-ui/themes";
import workshopIcon from "../../../src-tauri/icons/32x32.png";
import type { View } from "../app/appTypes";
import type { Server } from "../../types/server";

type Destination = Extract<View, "home" | "questGuide" | "team" | "scheduler" | "chaldea">;

const destinations: { view: Destination; label: string; cnOnly?: boolean }[] = [
  { view: "home", label: "工坊总览" },
  { view: "questGuide", label: "0 AP 清理", cnOnly: true },
  { view: "team", label: "编队出击" },
  { view: "scheduler", label: "自动排程", cnOnly: true },
  { view: "chaldea", label: "迦勒底同步" },
];

interface WorkshopTopNavProps {
  view: View;
  server: Server | null;
  navigationLocked: boolean;
  settingsLockedReason?: string;
  onNavigate: (destination: Destination) => void;
  onOpenSettings: () => void;
}

export function WorkshopTopNav({ view, server, navigationLocked, settingsLockedReason, onNavigate, onOpenSettings }: WorkshopTopNavProps) {
  const current = view === "command" || view === "battle" ? "team" : view;
  return (
    <header className="workshop-topbar">
      <button className="workshop-brand" type="button" disabled={navigationLocked} onClick={() => onNavigate("home")}>
        <img src={workshopIcon} alt="" width="28" height="28" />
        <span>达·芬奇工房</span>
      </button>
      <nav className="workshop-nav" aria-label="工坊导航">
        {destinations.map(item => {
          const reason = item.cnOnly && server !== "CN"
            ? "仅国服可用，请点右上角设置切换到国服" : undefined;
          return (
            <button
              key={item.view}
              type="button"
              aria-current={current === item.view ? "page" : undefined}
              disabled={navigationLocked || !!reason}
              title={reason}
              aria-description={reason}
              onClick={() => onNavigate(item.view)}
            >
              {item.label}
            </button>
          );
        })}
      </nav>
      <IconButton aria-label="打开设置" title={settingsLockedReason ?? "打开设置"} aria-description={settingsLockedReason} variant="ghost" color="gray"
        disabled={!!settingsLockedReason} onClick={onOpenSettings}>
        <GearIcon width={19} height={19} />
      </IconButton>
    </header>
  );
}
