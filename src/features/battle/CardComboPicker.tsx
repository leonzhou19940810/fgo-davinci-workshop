import type { CardCombo } from "../../types/command";
import { CARD_COMBO_LABELS } from "./cardComboLabels";

const CRITICAL_HINT = "宝具按排好的位置放，其余自动选暴击率最高的卡，绿卡首张和三色连携的暴击加成也算在内。每回合多等约 1 秒，读不到暴击率时按下面的顺序出。";

export function CardComboPicker({ value, disabled = false, onChange }: {
  value: CardCombo | null;
  disabled?: boolean;
  onChange: (value: CardCombo | null) => void;
}) {
  const options: [CardCombo | null, string][] = [
    [null, "按顺序"],
    ...(Object.entries(CARD_COMBO_LABELS) as [CardCombo, string][]),
  ];
  return <div className="card-combo">
    <div className="card-combo-options" role="group" aria-label="出卡打法">
      {options.map(([option, label]) => <button type="button" key={label} disabled={disabled}
        aria-pressed={value === option} onClick={() => { if (value !== option) onChange(option); }}>{label}</button>)}
    </div>
    {value === "critical" && <p className="card-combo-hint">{CRITICAL_HINT}</p>}
  </div>;
}
