import { useState } from "react";
import { Badge, Box, Button, Flex, Text } from "@radix-ui/themes";
import type { QuestBattleIntel, QuestBossSummary } from "../../types/questGuide";

function formatHpShort(hp: number): string {
  if (hp >= 10_000) {
    return `${(hp / 10_000).toFixed(1).replace(/\.0$/, "")}万`;
  }
  return hp.toLocaleString();
}

function formatBossLine(boss: QuestBossSummary): string {
  const hp = boss.hpBars.map(formatHpShort).join(" / ");
  const callTag = boss.fromCallDeck ? "·召唤" : "";
  const traitPart = boss.traits.length > 0 ? ` · ${boss.traits.slice(0, 4).join("/")}` : "";
  return `${boss.name}（${boss.className}${callTag} ${hp}${traitPart}）`;
}

export function QuestBattleIntelSummary({
  intel,
  compact = false,
}: {
  intel: QuestBattleIntel;
  compact?: boolean;
}) {
  const [hintsOpen, setHintsOpen] = useState(!compact);
  const shownBosses = compact ? intel.bosses.slice(0, 2) : intel.bosses;
  const hasSummaryMeta =
    intel.enemyClasses.length > 0 ||
    intel.phaseSummaries.length > 0 ||
    intel.fieldTraits.length > 0;

  if (compact) {
    return (
      <Flex direction="column" gap="1" mt="1">
        {hasSummaryMeta && (
          <Text as="div" size="1" color="gray">
            {intel.enemyClasses.length > 0 && `敌方职阶：${intel.enemyClasses.slice(0, 6).join("/")}`}
            {intel.phaseSummaries.length > 0 &&
              `${intel.enemyClasses.length > 0 ? " · " : ""}${intel.phaseSummaries.slice(0, 2).join("；")}`}
            {intel.fieldTraits.length > 0 && ` · 场地：${intel.fieldTraits.slice(0, 3).join("/")}`}
          </Text>
        )}
        {shownBosses.length > 0 && (
          <Text as="div" size="1" color="gray">
            强敌：{shownBosses.map(formatBossLine).join("；")}
          </Text>
        )}
        {(intel.restrictions.length > 0 || intel.supportOnly || intel.disableCommandSpells || intel.disableMasterSkills) && (
          <Text as="div" size="1" color="amber">
            {intel.restrictions.length > 0 && `编队限制：${intel.restrictions.join("；")}`}
            {intel.supportOnly && `${intel.restrictions.length > 0 ? " · " : ""}系统固定助战（无需自配队）`}
            {(intel.disableCommandSpells || intel.disableMasterSkills) &&
              `${intel.restrictions.length > 0 || intel.supportOnly ? " · " : ""}${
                intel.disableCommandSpells && intel.disableMasterSkills
                  ? "禁用令咒与御主技能"
                  : intel.disableCommandSpells
                    ? "禁用令咒"
                    : "禁用御主技能"
              }`}
          </Text>
        )}
        {intel.hints.length > 0 && (
          <Box>
            <Button
              type="button"
              size="1"
              variant="ghost"
              color="gray"
              onClick={() => setHintsOpen(v => !v)}
            >
              {hintsOpen ? "收起官方攻略提示" : "查看官方攻略提示"}
            </Button>
            {hintsOpen && intel.hints.map((hint, idx) => (
              <Text key={idx} as="div" size="1" color="gray">
                攻略提示：{hint}
              </Text>
            ))}
          </Box>
        )}
      </Flex>
    );
  }

  return (
    <Flex
      direction="column"
      gap="2"
      p="2"
      style={{
        borderRadius: "var(--radius-2)",
        background: "var(--gray-a2)",
        border: "1px solid var(--gray-a4)",
      }}
    >
      <Flex align="center" gap="2" wrap="wrap">
        <Text size="1" weight="bold">战斗与机制情报</Text>
        {intel.specialReasons.map(reason => (
          <Badge key={reason} size="1" color="amber" variant="soft">{reason}</Badge>
        ))}
        {intel.enemyClasses.length > 0 && (
          <Badge size="1" color="gray" variant="soft">
            敌方：{intel.enemyClasses.join("/")}
          </Badge>
        )}
        {intel.fieldTraits.length > 0 && (
          <Badge size="1" color="blue" variant="soft">
            场地：{intel.fieldTraits.join("/")}
          </Badge>
        )}
      </Flex>

      {intel.phaseSummaries.length > 0 && (
        <Text as="div" size="1" color="gray">
          波次概览：{intel.phaseSummaries.join(" ｜ ")}
        </Text>
      )}

      {shownBosses.length > 0 && (
        <Flex direction="column" gap="1">
          {shownBosses.map((boss, idx) => (
            <Text key={`${boss.name}-${idx}`} as="div" size="1">
              • {formatBossLine(boss)}
            </Text>
          ))}
        </Flex>
      )}

      {(intel.restrictions.length > 0 || intel.supportOnly || intel.disableContinue || intel.disableCommandSpells || intel.disableMasterSkills) && (
        <Text as="div" size="1" color="amber">
          {[
            intel.restrictions.length > 0 ? `编队限制：${intel.restrictions.join("；")}` : "",
            intel.supportOnly ? "系统固定助战（无需自配队）" : "",
            intel.disableContinue ? "不可续关" : "",
            intel.disableCommandSpells ? "禁用令咒" : "",
            intel.disableMasterSkills ? "禁用御主技能" : "",
          ].filter(Boolean).join(" · ")}
        </Text>
      )}

      {intel.hints.length > 0 && (
        <Flex direction="column" gap="1">
          {intel.hints.map((hint, idx) => (
            <Text key={idx} as="div" size="1" color="gray">
              官方攻略提示：{hint}
            </Text>
          ))}
        </Flex>
      )}
    </Flex>
  );
}
