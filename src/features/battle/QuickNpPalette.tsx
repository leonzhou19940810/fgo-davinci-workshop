import { Button } from "@radix-ui/themes";
import { BattleActorIcon } from "../../components/common/BattleActorIcon";
import type { PartyMember } from "../team/partyServants";

/** A view over existing attack/strategy slots, never a second command store. */
export function QuickNpPalette({ members, faces, orders, disabled = false, toggle = false, available, onSelect }: {
  members: PartyMember[];
  faces: Record<string, string | null>;
  orders: number[][];
  disabled?: boolean;
  toggle?: boolean;
  available?: boolean[];
  onSelect: (index: number) => void;
}) {
  return <div className="quick-np-palette" role="group" aria-label="快捷宝具">
    {members.slice(0, 3).map((member, index) => {
      const servant = member.servant;
      const selected = (orders[index]?.length ?? 0) > 0;
      const name = servant?.name_cn ?? `位置 ${index + 1}`;
      const color = servant?.noblePhantasmCard;
      return <Button key={member.memberId ?? index} type="button" variant="soft"
        className={`quick-np-button${selected ? " is-selected" : ""}`}
        data-card-color={color ?? "any"} aria-pressed={selected}
        disabled={!servant || disabled || available?.[index] === false} title={servant?.noblePhantasmName ?? undefined}
        aria-label={`${toggle && selected ? "取消" : "添加"}${name}宝具`}
        onClick={() => onSelect(index)}>
        <span className="quick-np-portrait">
          <BattleActorIcon kind="servant" src={servant ? faces[servant.variantKey] : null}
            label={name} isSupport={member.isSupport} size="button" />
        </span>
        {selected && <span className="quick-np-order" aria-label={`出卡顺序 ${orders[index].join("、")}`}>{orders[index].join("·")}</span>}
        <span className="quick-np-copy"><b>{servant?.name_cn ?? "未配置"}</b>
          <small>{member.isSupport ? "助战 · " : ""}{color ? { arts: "Arts", buster: "Buster", quick: "Quick" }[color] : ""} 宝具</small>
        </span>
      </Button>;
    })}
  </div>;
}
