import { convertFileSrc } from "../../tauri";
import { useState, useMemo, useRef, useCallback } from "react";
import {
  Button,
  Checkbox,
  Dialog,
  Flex,
  HoverCard,
  Select,
  Text,
  TextField,
} from "@radix-ui/themes";
import { CheckIcon, MagnifyingGlassIcon } from "@radix-ui/react-icons";
import type {
  CraftEssence,
  CraftEssenceCategory,
  CraftEssenceBonusDetail,
} from "../../types/craftEssence";
import type { SupportGrandBondCeMode } from "../../types/project";
import { useCeCards } from "./contentGridAssets";
import { SUPPORT_CE_LIMIT } from "./supportCraftEssenceLimit";
import { useCraftEssencePickerData } from "./useCraftEssencePickerData";

function BonusContent({ detail }: { detail: CraftEssenceBonusDetail }) {
  return <span className="ce-bonus-effect">
    {detail.icons?.map((icon) => <img key={icon.path} className="ce-bonus-item-icon" src={convertFileSrc(icon.path)} alt={icon.name} title={icon.name} />)}
    <span>{detail.text}</span>
  </span>;
}

interface CraftEssenceSelectDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSelect: (ce: CraftEssence) => void;
  multiSelect?: {
    grand: boolean;
    existingCount: number;
    onSelectMultiple: (selected: CraftEssence[], mlbRequired?: boolean) => void;
  };
  craftEssences: CraftEssence[];
  mlbRequired?: boolean;
  onMlbRequiredChange?: (required: boolean) => void;
  grandBondCeMode?: SupportGrandBondCeMode;
  onGrandBondCeModeChange?: (mode: SupportGrandBondCeMode) => void;
  disabledIds?: number[];
  grandBondOnly?: boolean;
  servantId?: number | null;
  ownedCeIds?: Set<number>;
}

const ROW_HEIGHT = 40;
const OVERSCAN = 4;
const VIEWPORT_H = 420;
const RARITY_FILTER_OPTIONS = [null, 5, 4, 3, 2, 1] as const;

const CATEGORY_FILTER_OPTIONS: {
  value: CraftEssenceCategory | "recommended" | null;
  label: string;
}[] = [
  { value: null, label: "全部类型" },
  { value: "recommended", label: "推荐" },
  { value: "normal", label: "常规" },
  { value: "manaExchange", label: "魔力棱镜/进阶关卡礼装" },
  { value: "event", label: "活动礼装" },
  { value: "eventReward", label: "活动报酬礼装" },
];

function craftEssenceSearchText(ce: CraftEssence) {
  return [ce.name, ...(ce.nameAliases ?? []), ce.nameLink ?? ""]
    .join(" ")
    .toLowerCase();
}

function CraftEssenceCardThumbnail({
  craftEssence,
  src,
}: {
  craftEssence: CraftEssence;
  src: string;
}) {
  return (
    <HoverCard.Root openDelay={150} closeDelay={100}>
      <HoverCard.Trigger>
        <span className="ce-card-thumbnail-trigger">
          <img className="ce-card-thumbnail" src={src} alt="" />
        </span>
      </HoverCard.Trigger>
      <HoverCard.Content
        className="ce-card-preview"
        side="left"
        align="center"
        sideOffset={8}
      >
        <img src={src} alt={`${craftEssence.name} 卡面预览`} />
      </HoverCard.Content>
    </HoverCard.Root>
  );
}

/**
 * Picker for craft essences. Modeled after `ServantSelectDialog` but
 * simpler: Rust normalizes the catalog and owns recommendation eligibility.
 * `disabledIds` only prevents selecting the same CE twice inside one
 * managed support slot; duplicate CEs across different team slots remain
 * valid.
 *
 * The CE catalog has ~2600 entries, so we render the list with a tiny
 * fixed-row-height windowed renderer instead of mounting every option.
 * Only the rows visible in the 420px viewport (+ overscan) are mounted,
 * keeping open/scroll snappy.
 */
export function CraftEssenceSelectDialog(props: CraftEssenceSelectDialogProps) {
  return props.open ? (
    <OpenCraftEssenceSelectDialog
      key={props.grandBondOnly ? `bond:${props.servantId ?? "none"}` : "normal"}
      {...props}
    />
  ) : null;
}

function OpenCraftEssenceSelectDialog({
  open,
  onOpenChange,
  onSelect,
  multiSelect,
  craftEssences: fallbackCatalog,
  mlbRequired,
  onMlbRequiredChange,
  grandBondCeMode,
  onGrandBondCeModeChange,
  disabledIds = [],
  grandBondOnly = false,
  servantId = null,
  ownedCeIds,
}: CraftEssenceSelectDialogProps) {
  const { craftEssences, recommendedIds, bonusDetails, emptyReason, loading, error } =
    useCraftEssencePickerData(fallbackCatalog, grandBondOnly, servantId);
  const [search, setSearch] = useState("");
  const [onlyOwned, setOnlyOwned] = useState(false);
  const [categoryFilter, setCategoryFilter] =
    useState<CraftEssenceCategory | "recommended" | null>("recommended");
  const [rarityFilter, setRarityFilter] = useState<number | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  const scrollRef = useRef<HTMLDivElement>(null);
  // null keeps single-click selection. An empty array starts a new batch.
  const [pendingCes, setPendingCes] = useState<CraftEssence[] | null>(null);
  const [pendingMlbRequired, setPendingMlbRequired] = useState<boolean | null>(null);
  const existingCount = multiSelect?.existingCount ?? 0;
  const canSelectMultiple = multiSelect && !grandBondOnly && existingCount < SUPPORT_CE_LIMIT;
  const selectedCes = canSelectMultiple ? pendingCes : null;
  const selectedIds = useMemo(() => new Set(selectedCes?.map(ce => ce.id)), [selectedCes]);
  const totalCount = existingCount + selectedIds.size;
  const matchRule = multiSelect?.grand ? "命中任意一张即匹配，1/3 号位自动互换" : "命中任意一张即匹配";

  const filtered = useMemo(() => {
    const byId = new Map(craftEssences.map((ce) => [ce.id, ce]));
    const candidates = !grandBondOnly && categoryFilter === "recommended"
      ? recommendedIds.map((id) => byId.get(id)).filter((ce): ce is CraftEssence => ce !== undefined)
      : craftEssences;
    const categoryAndRarityFiltered = candidates.filter((ce) => {
      if (!grandBondOnly && categoryFilter !== null && categoryFilter !== "recommended" && ce.category !== categoryFilter) return false;
      if (!grandBondOnly && rarityFilter !== null && ce.rarity !== rarityFilter) return false;
      if (onlyOwned && ownedCeIds?.size && !ownedCeIds.has(ce.id)) return false;
      return true;
    });
    if (!search.trim()) return categoryAndRarityFiltered;
    const q = search.toLowerCase().trim();
    return categoryAndRarityFiltered.filter((ce) =>
      craftEssenceSearchText(ce).includes(q)
    );
  }, [craftEssences, recommendedIds, grandBondOnly, search, categoryFilter, rarityFilter, onlyOwned, ownedCeIds]);
  const disabledIdSet = useMemo(() => new Set(disabledIds), [disabledIds]);
  const isDisabled = useCallback(
    (id: number) => disabledIdSet.has(id) || (totalCount >= SUPPORT_CE_LIMIT && !selectedIds.has(id)),
    [disabledIdSet, totalCount, selectedIds]
  );

  // Clamp at read-time rather than via a setState-in-effect (which the
  // lint rule rejects). The stored `activeIndex` may briefly exceed the
  // current `filtered.length` when the search shrinks the list; we just
  // never render past the end.
  const safeActiveIndex =
    filtered.length === 0
      ? 0
      : Math.min(activeIndex, filtered.length - 1);

  const startIndex = Math.max(
    0,
    Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN
  );
  const endIndex = Math.min(
    filtered.length,
    Math.ceil((scrollTop + VIEWPORT_H) / ROW_HEIGHT) + OVERSCAN
  );
  const visible = filtered.slice(startIndex, endIndex);
  const ceCardSrcById = useCeCards(visible.map((ce) => ce.id));

  const resetScroll = useCallback(() => {
    setScrollTop(0);
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
    }
  }, []);

  const handleOpenChange = useCallback(
    (nextOpen: boolean) => {
      onOpenChange(nextOpen);
      if (!nextOpen) {
        setPendingCes(null);
        setPendingMlbRequired(null);
        setSearch("");
        setOnlyOwned(false);
        setCategoryFilter("recommended");
        setRarityFilter(null);
        setActiveIndex(0);
        resetScroll();
      }
    },
    [onOpenChange, resetScroll]
  );

  const handleSelect = useCallback(
    (ce: CraftEssence) => {
      if (isDisabled(ce.id)) return;
      if (selectedCes) {
        setPendingCes(selectedIds.has(ce.id)
          ? selectedCes.filter(item => item.id !== ce.id)
          : [...selectedCes, ce]);
        return;
      }
      onSelect(ce);
      handleOpenChange(false);
    },
    [isDisabled, selectedCes, selectedIds, onSelect, handleOpenChange]
  );

  const ensureVisible = useCallback((index: number) => {
    const el = scrollRef.current;
    if (!el) return;
    const top = index * ROW_HEIGHT;
    const bottom = top + ROW_HEIGHT;
    if (top < el.scrollTop) {
      el.scrollTop = top;
    } else if (bottom > el.scrollTop + el.clientHeight) {
      el.scrollTop = bottom - el.clientHeight;
    }
  }, []);

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (filtered.length === 0) return;

      switch (e.key) {
        case "ArrowDown": {
          e.preventDefault();
          const next = Math.min(
            safeActiveIndex + 1,
            filtered.length - 1
          );
          setActiveIndex(next);
          ensureVisible(next);
          break;
        }
        case "ArrowUp": {
          e.preventDefault();
          const prev = Math.max(safeActiveIndex - 1, 0);
          setActiveIndex(prev);
          ensureVisible(prev);
          break;
        }
        case "Enter": {
          e.preventDefault();
          if (filtered[safeActiveIndex]) {
            handleSelect(filtered[safeActiveIndex]);
          }
          break;
        }
      }
    },
    [filtered, safeActiveIndex, handleSelect, ensureVisible]
  );

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <Dialog.Content maxWidth={canSelectMultiple ? "680px" : "560px"} className="servant-dialog">
        <Dialog.Title size="4">选择礼装</Dialog.Title>

        <TextField.Root
          placeholder="搜索礼装名称..."
          size="2"
          value={search}
          onChange={(e) => {
            setSearch(e.target.value);
            setActiveIndex(0);
            resetScroll();
          }}
          onKeyDown={handleKeyDown}
          className="servant-search"
        >
          <TextField.Slot>
            <MagnifyingGlassIcon />
          </TextField.Slot>
        </TextField.Root>

        {!grandBondOnly && <Flex gap="2" className="ce-filter-row">
          <div
            className="ce-category-filter-grid"
            role="group"
            aria-label="礼装类型筛选"
          >
            {CATEGORY_FILTER_OPTIONS.map((option) => {
              const selected = categoryFilter === option.value;
              return (
                <button
                  key={option.value ?? "all"}
                  type="button"
                  className={`ce-filter-button${selected ? " selected" : ""}`}
                  aria-label={option.label}
                  aria-pressed={selected}
                  onClick={() => {
                    setCategoryFilter(option.value);
                    setActiveIndex(0);
                    resetScroll();
                  }}
                >
                  {option.label}
                </button>
              );
            })}
          </div>
          <div
            className="ce-rarity-filter-grid"
            role="group"
            aria-label="礼装星级筛选"
          >
            {RARITY_FILTER_OPTIONS.map((rarity) => {
              const selected = rarityFilter === rarity;
              const label = rarity === null ? "全部星级" : `★${rarity}`;
              return (
                <button
                  key={rarity ?? "all"}
                  type="button"
                  className={`ce-filter-button${selected ? " selected" : ""}`}
                  aria-label={label}
                  aria-pressed={selected}
                  onClick={() => {
                    setRarityFilter(rarity);
                    setActiveIndex(0);
                    resetScroll();
                  }}
                >
                  {rarity === null ? "全部" : `★${rarity}`}
                </button>
              );
            })}
          </div>
        </Flex>}

        {(onMlbRequiredChange || canSelectMultiple || (ownedCeIds && ownedCeIds.size > 0)) && (
          <Flex gap="3" align="center" wrap="wrap" mt="3">
            {ownedCeIds && ownedCeIds.size > 0 && (
              <label className="ce-select-option">
                <Checkbox
                  checked={onlyOwned}
                  onCheckedChange={(checked) => {
                    setOnlyOwned(checked === true);
                    setActiveIndex(0);
                    resetScroll();
                  }}
                />
                <Text size="2">仅显示已持有（{ownedCeIds.size}）</Text>
              </label>
            )}
            {onMlbRequiredChange && (
              <label className="ce-select-option">
                <Checkbox
                  checked={selectedCes !== null && pendingMlbRequired !== null
                    ? pendingMlbRequired
                    : (mlbRequired ?? true)}
                  onCheckedChange={(checked) => {
                    if (selectedCes !== null) setPendingMlbRequired(checked === true);
                    else onMlbRequiredChange(checked === true);
                  }}
                />
                <Text size="2">满破礼装</Text>
              </label>
            )}
            {canSelectMultiple && (
              <label className="ce-select-option">
                <Checkbox
                  checked={selectedCes !== null}
                  onCheckedChange={(checked) => {
                    setPendingCes(checked === true ? [] : null);
                    // An untouched batch follows the latest single-select save.
                    setPendingMlbRequired(null);
                  }}
                />
                <Text size="2">多选礼装（最多 {SUPPORT_CE_LIMIT} 张）</Text>
              </label>
            )}
            {onGrandBondCeModeChange && (
              <Flex gap="2" align="center">
                <Text size="2" color="gray">
                  牵绊形态
                </Text>
                <Select.Root
                  value={grandBondCeMode ?? "any"}
                  onValueChange={(value) =>
                    onGrandBondCeModeChange(value as SupportGrandBondCeMode)
                  }
                >
                  <Select.Trigger aria-label="冠位牵绊礼装形态" />
                  <Select.Content>
                    <Select.Item value="any">任意</Select.Item>
                    <Select.Item value="bond">通常效果（原始牵绊）</Select.Item>
                    <Select.Item value="bondNp">自充 50%（冠位连接）</Select.Item>
                  </Select.Content>
                </Select.Root>
              </Flex>
            )}
          </Flex>
        )}
        {canSelectMultiple && (
          <Text size="1" color="gray" mt="1" as="p">
            {selectedCes
              ? `点击列表可连选多张备选礼装（${matchRule}），选完点下方确认`
              : `勾选「多选礼装」可一次连选多张备选（${matchRule}）；单选后也可点击礼装或悬停 + 追加`}
          </Text>
        )}

        {error && <Text as="p" size="2" color="red">加载礼装推荐失败：{error}</Text>}

        <div
          className="ce-list-scroll"
          ref={scrollRef}
          onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
        >
          {loading || filtered.length === 0 ? (
            <Flex align="center" justify="center" py="6">
              <Text size="2" color="gray">
                {loading ? "正在加载礼装…" : emptyReason ?? "未找到匹配的礼装"}
              </Text>
            </Flex>
          ) : (
            <div
              style={{
                height: filtered.length * ROW_HEIGHT,
                position: "relative",
              }}
              role="listbox"
              aria-label="礼装列表"
              aria-multiselectable={selectedCes ? true : undefined}
            >
              {visible.map((ce, i) => {
                const index = startIndex + i;
                const cardSrc = ceCardSrcById[ce.id];
                const checked = selectedIds.has(ce.id);
                const disabled = isDisabled(ce.id);
                return (
                  <button
                    key={ce.id}
                    type="button"
                    role="option"
                    aria-selected={selectedCes ? checked : index === safeActiveIndex}
                    aria-disabled={disabled}
                    disabled={disabled}
                    className={`servant-option ${index === safeActiveIndex ? "focused" : ""}`}
                    style={{
                      position: "absolute",
                      top: index * ROW_HEIGHT,
                      left: 0,
                      right: 0,
                      height: ROW_HEIGHT,
                    }}
                    onClick={() => handleSelect(ce)}
                    onMouseEnter={() => setActiveIndex(index)}
                  >
                    <div className="ce-option-content">
                      {selectedCes && (
                        <span className="ce-option-check" aria-hidden="true">
                          {checked && <CheckIcon />}
                        </span>
                      )}
                      <div className="ce-option-text">
                        <Flex align="center" gap="3">
                          <Text size="1" color="gray" style={{ minWidth: "3em" }}>
                            #{ce.id}
                          </Text>
                          <Text size="2" weight="medium" className="ce-option-name" title={ce.name}>
                            {ce.name}
                          </Text>
                        </Flex>
                      </div>
                      {bonusDetails[ce.id]?.length > 0 && (
                        <HoverCard.Root openDelay={150}>
                          <HoverCard.Trigger>
                            <Text size="1" color="gray" className="ce-bonus-summary" tabIndex={0}>
                              {bonusDetails[ce.id].map((detail, i) => <span key={i}>
                                {i > 0 && "；"}<BonusContent detail={detail} />
                              </span>)}
                            </Text>
                          </HoverCard.Trigger>
                          <HoverCard.Content maxWidth="440px">
                            <Flex direction="column" gap="2">
                              {bonusDetails[ce.id].map((detail, i) => (
                                <Text key={i} size="2"><BonusContent detail={detail} /></Text>
                              ))}
                            </Flex>
                          </HoverCard.Content>
                        </HoverCard.Root>
                      )}
                      {cardSrc && (
                        <CraftEssenceCardThumbnail craftEssence={ce} src={cardSrc} />
                      )}
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
        {multiSelect && selectedCes && (
          <Flex mt="3" align="center" justify="between" gap="3">
            <Text size="2" color="gray" aria-live="polite">已选 {totalCount}/{SUPPORT_CE_LIMIT} 张</Text>
            <Flex gap="2">
              <Dialog.Close>
                <Button type="button" color="gray" variant="soft">取消</Button>
              </Dialog.Close>
              <Button
                type="button"
                disabled={selectedCes.length === 0}
                onClick={() => {
                  multiSelect.onSelectMultiple(
                    selectedCes,
                    pendingMlbRequired ?? undefined,
                  );
                  handleOpenChange(false);
                }}
              >
                确认选择
              </Button>
            </Flex>
          </Flex>
        )}
      </Dialog.Content>
    </Dialog.Root>
  );
}
