import { GridIcon, MagnifyingGlassIcon, PersonIcon, RowsIcon, SizeIcon } from "@radix-ui/react-icons";
import {
  Badge,
  Button,
  Dialog,
  Flex,
  IconButton,
  Select,
  Switch,
  Text,
  TextField,
  Tooltip,
} from "@radix-ui/themes";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "../../tauri";
import type { ServantPickerAction, ServantPickerSettings } from "../../types/appUiSettings";
import type { Servant, TeamBondBonuses, TeamBondCeInput } from "../../types/servant";
import { PortraitSelectDialog } from "./PortraitSelectDialog";
import {
  CLASS_FILTER_OPTIONS,
  GRID_GAP,
  GRID_MAX_COLUMNS,
  GRID_SIZES,
  OVERSCAN,
  RARITY_FILTER_OPTIONS,
  ROW_HEIGHT,
  VIEWPORT_H,
  aliasMatchesSearch,
  displayCnName,
  getServantClassIcon,
  normalizeClassFilter
} from "./servantPickerModel";

function bonusText(percent: number, flat: number) {
  return [percent && `+${percent}%`, flat && `+${flat}`].filter(Boolean).join(" ");
}

interface ServantSelectDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSelect: (servant: Servant) => void;
  onSelectAnySupport?: () => Promise<void>;
  servants: Servant[];
  /**
   * Servant ids to hide from the picker. Used by the team-builder to
   * prevent the same servant from being picked into two non-support
   * slots at once. Defaults to nothing-disabled, so callers (like the
   * support slot) that want to allow duplicates can simply omit it.
   */
  disabledIds?: number[];
  bondEquipment?: { key: string; id: number; borrowed: boolean; name: string; mlb?: boolean | null; alternative?: boolean }[];
  defaultClassFilter?: string;
  portraitRefreshKey?: number;
  onPortraitSaved?: () => void;
  ownedServantIds?: Set<number>;
  bondByServantId?: Map<number, { level: number; cap: number | null; canUseDreamfire: boolean }>;
}

export function ServantSelectDialog({
  open,
  onOpenChange,
  onSelect,
  onSelectAnySupport,
  servants,
  disabledIds,
  bondEquipment,
  defaultClassFilter,
  portraitRefreshKey,
  onPortraitSaved,
  ownedServantIds,
  bondByServantId
}: ServantSelectDialogProps) {
  const [recommend, setRecommend] = useState(false);
  const [onlyOwned, setOnlyOwned] = useState(false);
  const [chosenEquipment, setChosenEquipment] = useState("");
  const source = bondEquipment?.find(item => item.key === chosenEquipment);
  const equipped = bondEquipment?.filter(ce => !ce.alternative) ?? [];
  const items: TeamBondCeInput[] = (source ? [source] : equipped)
    .map(({ id, borrowed, name, mlb }) => ({ ceId: id, borrowed, name, mlb }));
  const [targets, setTargets] = useState<(TeamBondBonuses & { key: string }) | null>(null);
  const targetKey = open && recommend && items.length ? JSON.stringify(items) : "";
  useEffect(() => {
    if (!targetKey) return;
    let current = true;
    setTargets(null);
    invoke<TeamBondBonuses>("get_team_bond_bonuses", { items: JSON.parse(targetKey) })
      .then(result => { if (current) setTargets({ ...result, key: targetKey }); })
      .catch(() => { if (current) setTargets({ key: targetKey, bonusesByServant: {}, summary: "读取礼装资料失败", warnings: [] }); });
    return () => { current = false; };
  }, [targetKey]);
  const currentTargets = targetKey && targets?.key === targetKey ? targets : null;
  const [search, setSearch] = useState("");
  const [selectingAnySupport, setSelectingAnySupport] = useState(false);
  const [anySupportError, setAnySupportError] = useState<string | null>(null);
  const [pickerSettings, setPickerSettings] = useState<ServantPickerSettings | null>(null);
  const [savingPickerSettings, setSavingPickerSettings] = useState(false);
  const [pickerSettingsError, setPickerSettingsError] = useState<string | null>(null);
  const [viewportWidth, setViewportWidth] = useState(520);
  const [classFilter, setClassFilter] = useState(
    normalizeClassFilter(defaultClassFilter)
  );
  const [rarityFilter, setRarityFilter] = useState<number | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  const [faceSrcByKey, setFaceSrcByKey] = useState<Record<string, string | null>>({});
  const [portraitTarget, setPortraitTarget] = useState<Servant | null>(null);
  const [localPortraitRefreshKey, setLocalPortraitRefreshKey] = useState(0);
  const scrollRef = useRef<HTMLDivElement>(null);
  const lastFaceRefreshToken = useRef<string | null>(null);

  const classOptions = useMemo(
    () => [
      CLASS_FILTER_OPTIONS[0],
      ...CLASS_FILTER_OPTIONS.slice(1).filter((option) =>
        servants.some((servant) => option.servantClasses.includes(servant.class))
      ),
    ],
    [servants]
  );
  // Hide already-picked servants entirely. Filtering (vs disabling) keeps
  // keyboard navigation simple — every visible item is selectable, so we
  // never have to skip-over disabled rows on ArrowUp/Down.
  const filtered = useMemo(() => {
    const blocked = new Set(disabledIds ?? []);
    const pool = blocked.size
      ? servants.filter((s) => !blocked.has(s.id))
      : servants;
    const filteredPool = pool.filter((s) => {
      const selectedClass = CLASS_FILTER_OPTIONS.find(
        (option) => option.value === classFilter
      );
      if (
        selectedClass &&
        selectedClass.value &&
        !selectedClass.servantClasses.includes(s.class)
      ) {
        return false;
      }
      if (rarityFilter !== null && s.rarity !== rarityFilter) return false;
      if (onlyOwned && ownedServantIds?.size && !ownedServantIds.has(s.id)) return false;
      return true;
    });
    if (currentTargets) {
      const scores = currentTargets.bonusesByServant;
      filteredPool.sort((a, b) =>
        (scores[b.id]?.totalPercent ?? 0) - (scores[a.id]?.totalPercent ?? 0)
        || (scores[b.id]?.totalFlat ?? 0) - (scores[a.id]?.totalFlat ?? 0));
    }
    if (!search.trim()) return filteredPool;
    const q = search.toLowerCase().trim();
    return filteredPool.filter(
      (s) =>
        displayCnName(s).toLowerCase().includes(q) ||
        s.name_cn.toLowerCase().includes(q) ||
        (s.name_cn_server ?? "").toLowerCase().includes(q) ||
        s.name_en.toLowerCase().includes(q) ||
        s.name_jp.includes(q) ||
        (s.name_other ?? "").toLowerCase().includes(q) ||
        (s.noblePhantasmName ?? "").toLowerCase().includes(q) ||
        aliasMatchesSearch(s, q)
    );
  }, [servants, search, classFilter, rarityFilter, disabledIds, currentTargets, onlyOwned, ownedServantIds]);

  useEffect(() => {
    if (!classFilter) return;
    if (!classOptions.some((option) => option.value === classFilter)) {
      setClassFilter("");
    }
  }, [classFilter, classOptions]);

  const safeActiveIndex =
    filtered.length === 0 ? 0 : Math.min(activeIndex, filtered.length - 1);

  const isGrid = pickerSettings?.layout === "grid";
  const gridSize = pickerSettings ? GRID_SIZES[pickerSettings.gridSize] : null;
  // Leave room for a combined percentage and fixed reward in small grids.
  const labelWidth = useMemo(() => {
    if (!currentTargets || !isGrid) return 0;
    return Object.values(currentTargets.bonusesByServant).reduce((width, bonus) =>
      Math.max(width, bonusText(bonus.totalPercent, bonus.totalFlat).length * 7 + 4), 0);
  }, [currentTargets, isGrid]);
  const columns = isGrid && gridSize
    ? Math.max(1, Math.min(
      GRID_MAX_COLUMNS,
      Math.floor((viewportWidth + GRID_GAP) / (Math.max(gridSize.faceSize, labelWidth) + 8 + GRID_GAP)),
    ))
    : 1;
  const rowHeight = (isGrid && gridSize ? gridSize.faceSize + 8 + GRID_GAP : ROW_HEIGHT) + (targetKey ? 18 : 0);
  const rowCount = Math.ceil(filtered.length / columns);

  useEffect(() => {
    const el = scrollRef.current;
    if (!open || !el) return;
    const updateWidth = () => {
      if (el.clientWidth > 0) setViewportWidth(el.clientWidth);
    };
    updateWidth();
    const observer = new ResizeObserver(updateWidth);
    observer.observe(el);
    return () => observer.disconnect();
  }, [open, isGrid]);

  const startIndex = Math.max(
    0,
    Math.floor(scrollTop / rowHeight) - OVERSCAN
  ) * columns;
  const endIndex = Math.min(
    filtered.length,
    (Math.ceil((scrollTop + VIEWPORT_H) / rowHeight) + OVERSCAN) * columns
  );
  const visible = useMemo(
    () => filtered.slice(startIndex, endIndex),
    [filtered, startIndex, endIndex]
  );

  const faceEntries = useMemo(
    () =>
      visible.map((s) => ({
        variantKey: s.variantKey,
        id: s.id,
        faceId: s.faceId ?? null,
      })),
    [visible]
  );

  useEffect(() => {
    const refreshToken = `${portraitRefreshKey ?? 0}:${localPortraitRefreshKey}`;
    const forceRefresh = lastFaceRefreshToken.current !== refreshToken;
    lastFaceRefreshToken.current = refreshToken;
    const missing = forceRefresh
      ? faceEntries
      : faceEntries.filter((entry) => !(entry.variantKey in faceSrcByKey));
    if (missing.length === 0) return;
    let cancelled = false;
    Promise.all(
      missing.map((entry) =>
        invoke<string | null>("get_servant_face_path", {
          servantId: entry.id,
          faceId: entry.faceId,
          variantKey: entry.variantKey,
        })
          .then((path) => [entry.variantKey, path ? convertFileSrc(path) : null] as const)
          .catch(() => [entry.variantKey, null] as const)
      )
    ).then((results) => {
      if (cancelled) return;
      setFaceSrcByKey((prev) => {
        const next = forceRefresh ? {} : { ...prev };
        for (const [variantKey, src] of results) {
          next[variantKey] = src;
        }
        return next;
      });
    });
    return () => {
      cancelled = true;
    };
    // `faceSrcByKey` is intentionally excluded; this effect should fetch
    // only when the visible id set or a portrait refresh key changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [faceEntries, portraitRefreshKey, localPortraitRefreshKey]);

  const resetScroll = useCallback(() => {
    setScrollTop(0);
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setPickerSettings(null);
    setPickerSettingsError(null);
    invoke<ServantPickerSettings>("get_servant_picker_settings")
      .then((settings) => {
        if (cancelled) return;
        setPickerSettings(settings);
        setActiveIndex(0);
        resetScroll();
      })
      .catch((error: unknown) => {
        if (!cancelled) setPickerSettingsError(`读取显示设置失败：${String(error)}`);
      });
    return () => { cancelled = true; };
  }, [open, resetScroll]);

  const changePickerSettings = async (action: ServantPickerAction) => {
    if (!pickerSettings || savingPickerSettings) return;
    setSavingPickerSettings(true);
    setPickerSettingsError(null);
    try {
      const saved = await invoke<ServantPickerSettings>("update_servant_picker_settings", { action });
      setPickerSettings(saved);
      setActiveIndex(0);
      resetScroll();
    } catch (error) {
      setPickerSettingsError(`保存显示设置失败：${String(error)}`);
    } finally {
      setSavingPickerSettings(false);
    }
  };

  useEffect(() => {
    if (!open) return;
    setClassFilter(normalizeClassFilter(defaultClassFilter));
    setActiveIndex(0);
    resetScroll();
  }, [open, defaultClassFilter, resetScroll]);

  const handleSelect = useCallback(
    (servant: Servant) => {
      if (selectingAnySupport) return;
      onSelect(servant);
      onOpenChange(false);
      setSearch("");
      setActiveIndex(0);
      resetScroll();
    },
    [onSelect, onOpenChange, resetScroll, selectingAnySupport]
  );

  const handleOpenChange = useCallback(
    (nextOpen: boolean) => {
      setAnySupportError(null);
      onOpenChange(nextOpen);
      if (nextOpen) {
        setClassFilter(normalizeClassFilter(defaultClassFilter));
        setActiveIndex(0);
        resetScroll();
        return;
      }
      if (!nextOpen) {
        setSearch("");
        setClassFilter("");
        setRarityFilter(null);
        setOnlyOwned(false);
        setActiveIndex(0);
        resetScroll();
      }
    },
    [defaultClassFilter, onOpenChange, resetScroll]
  );

  const handleSelectAnySupport = async () => {
    if (!onSelectAnySupport || selectingAnySupport) return;
    setSelectingAnySupport(true);
    setAnySupportError(null);
    try {
      await onSelectAnySupport();
      handleOpenChange(false);
    } catch (error) {
      setAnySupportError(`设置从者不限失败：${error instanceof Error ? error.message : String(error)}`);
    } finally {
      setSelectingAnySupport(false);
    }
  };

  const ensureVisible = useCallback((index: number) => {
    const el = scrollRef.current;
    if (!el) return;
    const top = Math.floor(index / columns) * rowHeight;
    const bottom = top + rowHeight;
    if (top < el.scrollTop) {
      el.scrollTop = top;
    } else if (bottom > el.scrollTop + el.clientHeight) {
      el.scrollTop = bottom - el.clientHeight;
    }
  }, [columns, rowHeight]);

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (filtered.length === 0) return;

      switch (e.key) {
        case "ArrowDown": {
          e.preventDefault();
          const next = Math.min(safeActiveIndex + columns, filtered.length - 1);
          setActiveIndex(next);
          ensureVisible(next);
          break;
        }
        case "ArrowUp": {
          e.preventDefault();
          const prev = Math.max(safeActiveIndex - columns, 0);
          setActiveIndex(prev);
          ensureVisible(prev);
          break;
        }
        case "ArrowLeft":
        case "ArrowRight": {
          // Keep horizontal arrows available for editing the search text.
          if (!isGrid || e.currentTarget instanceof HTMLInputElement) return;
          e.preventDefault();
          const next = Math.max(0, Math.min(
            safeActiveIndex + (e.key === "ArrowRight" ? 1 : -1),
            filtered.length - 1,
          ));
          setActiveIndex(next);
          ensureVisible(next);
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
    [filtered, safeActiveIndex, handleSelect, ensureVisible, columns, isGrid]
  );

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <Dialog.Content maxWidth="560px" className="servant-dialog">
        <Dialog.Title size="4">选择从者</Dialog.Title>
        {onSelectAnySupport && (
          <Flex direction="column" gap="1" mb="3">
            <Button
              type="button"
              variant="soft"
              size="2"
              style={{ alignSelf: "flex-start" }}
              loading={selectingAnySupport}
              onClick={() => void handleSelectAnySupport()}
            >
              <PersonIcon />从者不限
            </Button>
            <Text size="1" color="gray">仅按礼装条件选择，不限从者等级与技能</Text>
            {anySupportError && <Text size="1" color="red" role="alert">{anySupportError}</Text>}
          </Flex>
        )}
        {(bondEquipment || (ownedServantIds && ownedServantIds.size > 0)) && (
          <Flex className="bond-recommendation-controls" gap="3" align="center" wrap="wrap" mb="2">
            {ownedServantIds && ownedServantIds.size > 0 && (
              <Text as="label" size="2">
                <Flex as="span" align="center" gap="2">
                  <Switch
                    size="1"
                    checked={onlyOwned}
                    onCheckedChange={next => { setOnlyOwned(next); setActiveIndex(0); resetScroll(); }}
                  />
                  仅显示已持有（{ownedServantIds.size}）
                </Flex>
              </Text>
            )}
            {bondEquipment && <>
              <Text as="label" size="2">
                <Flex as="span" align="center" gap="2">
                  <Switch size="1" checked={recommend} onCheckedChange={next => {
                    setRecommend(next);
                    setChosenEquipment("");
                    setActiveIndex(0);
                    resetScroll();
                  }} />
                  羁绊点数加成礼装推荐
                </Flex>
              </Text>
              {recommend && (bondEquipment.length ? <>
                <Select.Root value={source?.key ?? "all"} onValueChange={key => { setChosenEquipment(key); setActiveIndex(0); resetScroll(); }} size="1">
                  <Select.Trigger aria-label="推荐依据的礼装" />
                  <Select.Content>
                    <Select.Item value="all">整队礼装叠加（全部 {equipped.length} 张）</Select.Item>
                    {bondEquipment.map(item => (
                      <Select.Item key={item.key} value={item.key}>
                        {item.borrowed ? "助战 · " : ""}{item.name}{item.mlb === false ? "（未满破）" : ""}
                      </Select.Item>
                    ))}
                  </Select.Content>
                </Select.Root>
                <Text size="1" color="gray" role="status">{currentTargets ? [currentTargets.summary, ...currentTargets.warnings].join(" · ") : targetKey && "正在匹配从者…"}
                  {!source && equipped.length < bondEquipment.length && " 助战多选礼装未计入，可单张查看"}
                  {items.some(ce => ce.mlb == null) && " · 未指定按满破估算"}</Text>
              </> : <Text size="1" color="gray">先在队伍中选择一张礼装</Text>)}
            </>}
          </Flex>
        )}

        <Flex align="center" gap="2" className="servant-search-row">
          <TextField.Root
            placeholder="搜索从者名称..."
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
          {isGrid && gridSize && (
            <Tooltip content={`头像大小：${gridSize.label}，点击切换为${gridSize.nextLabel}`}>
              <IconButton
                size="2"
                variant="outline"
                color="gray"
                aria-label={`调整头像大小（当前：${gridSize.label}）`}
                disabled={savingPickerSettings}
                onClick={() => void changePickerSettings("cycleGridSize")}
              >
                <SizeIcon />
              </IconButton>
            </Tooltip>
          )}
          <Tooltip content={isGrid ? "切换为列表布局" : "切换为网格布局"}>
            <IconButton
              size="2"
              variant="outline"
              color="gray"
              aria-label={isGrid ? "切换为列表布局" : "切换为网格布局"}
              disabled={!pickerSettings || savingPickerSettings}
              onClick={() => void changePickerSettings("toggleLayout")}
            >
              {isGrid ? <RowsIcon /> : <GridIcon />}
            </IconButton>
          </Tooltip>
        </Flex>

        {pickerSettingsError && <Text size="1" color="red" role="alert">{pickerSettingsError}</Text>}

        <Flex gap="2" className="servant-filter-row">
          <div
            className="servant-class-filter-grid"
            role="group"
            aria-label="职阶筛选"
          >
            {classOptions.map((option) => {
              const selected = classFilter === option.value;
              return (
                <button
                  key={option.value || "all"}
                  type="button"
                  className="servant-class-filter-button"
                  aria-label={option.label}
                  aria-pressed={selected}
                  title={option.label}
                  onClick={() => {
                    setClassFilter(option.value);
                    setActiveIndex(0);
                    resetScroll();
                  }}
                >
                  <img
                    className="servant-class-filter-icon silver"
                    src={option.icon}
                    alt=""
                  />
                  <img
                    className="servant-class-filter-icon gold"
                    src={option.selectedIcon}
                    alt=""
                  />
                </button>
              );
            })}
          </div>
          <div
            className="servant-rarity-filter-grid"
            role="group"
            aria-label="稀有度筛选"
          >
            {RARITY_FILTER_OPTIONS.map((rarity) => {
              const selected = rarityFilter === rarity;
              const label = rarity === null ? "全部稀有度" : `★${rarity}`;
              return (
                <button
                  key={rarity ?? "all"}
                  type="button"
                  className={`servant-rarity-filter-button${selected ? " selected" : ""}`}
                  aria-label={label}
                  aria-pressed={selected}
                  title={label}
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
        </Flex>

        <div
          className="servant-list-scroll"
          ref={scrollRef}
          onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
        >
          {filtered.length === 0 ? (
            <Flex align="center" justify="center" py="6">
              <Text size="2" color="gray">
                未找到匹配的从者
              </Text>
            </Flex>
          ) : (
            <div
              style={{
                height: rowCount * rowHeight,
                position: "relative",
              }}
              className={isGrid ? "servant-options-grid" : undefined}
              role="listbox"
              aria-label="从者列表"
            >
              {visible.map((servant, i) => {
                const index = startIndex + i;
                const classIcon = getServantClassIcon(servant);
                const bonus = currentTargets?.bonusesByServant[servant.id];
                const details = bonus?.matched.map(ce => `${ce.borrowed ? "助战 " : ""}${ce.name} ${bonusText(ce.percent, ce.flat)}`).join(" · ");
                const bondInfo = bondByServantId?.get(servant.id);
                const option = (
                  <button
                    key={servant.variantKey}
                    role="option"
                    aria-selected={index === safeActiveIndex}
                    aria-label={isGrid ? displayCnName(servant) : undefined}
                    data-bond-match={bonus ? true : undefined}
                    className={`servant-option ${index === safeActiveIndex ? "focused" : ""}`}
                    style={{
                      position: "absolute",
                      top: Math.floor(index / columns) * rowHeight,
                      left: `calc(${index % columns} * (100% + ${GRID_GAP}px) / ${columns})`,
                      width: `calc((100% - ${(columns - 1) * GRID_GAP}px) / ${columns})`,
                      height: rowHeight - (isGrid ? GRID_GAP : 0),
                    }}
                    onKeyDown={handleKeyDown}
                    onClick={() => handleSelect(servant)}
                    onContextMenu={(event) => {
                      event.preventDefault();
                      event.stopPropagation();
                      setPortraitTarget(servant);
                    }}
                    onMouseEnter={() => setActiveIndex(index)}
                  >
                    <div className="servant-option-content">
                      <div className="servant-face-stack">
                        <div
                          className="servant-face-frame"
                          style={isGrid && gridSize ? {
                            width: gridSize.faceSize,
                            height: gridSize.faceSize,
                            flexBasis: gridSize.faceSize,
                          } : undefined}
                        >
                          {faceSrcByKey[servant.variantKey] ? (
                            <img className="servant-face-image" src={faceSrcByKey[servant.variantKey] ?? ""} alt="" />
                          ) : (
                            <span>{servant.class.slice(0, 2)}</span>
                          )}
                          {isGrid && (
                            <img
                              className="servant-face-class-icon"
                              src={classIcon.icon}
                              alt={classIcon.label}
                              title={classIcon.label}
                            />
                          )}
                          <Text
                            className="servant-rarity"
                            aria-label={`稀有度 ${servant.rarity} 星`}
                          >
                            {"★".repeat(servant.rarity)}
                          </Text>
                        </div>
                        {bonus && <span className="bond-match-label">{bonusText(bonus.totalPercent, bonus.totalFlat)}</span>}
                      </div>
                      {!isGrid && (
                        <Flex direction="column" align="start" gap="1" className="servant-option-text">
                          <Flex align="center" gap="2" wrap="wrap" className="servant-option-name-row">
                            <img
                              src={classIcon.icon}
                              alt={classIcon.label}
                              title={classIcon.label}
                              className="servant-option-class-icon"
                            />
                            <Text size="2" weight="medium" className="servant-option-name" title={displayCnName(servant)}>
                              {displayCnName(servant)}
                            </Text>
                            {bondInfo && (
                              <Badge size="1" variant="soft" color={bondInfo.canUseDreamfire ? "purple" : "gray"} className="servant-bond-badge">
                                {bondInfo.canUseDreamfire ? `羁绊 ${bondInfo.level} · 可开梦火` : `羁绊 ${bondInfo.level}`}
                              </Badge>
                            )}
                          </Flex>
                          <Text size="1" className="servant-np-name" title={servant.noblePhantasmName ?? "宝具未记录"}>
                            {servant.noblePhantasmName ?? "宝具未记录"}
                          </Text>
                        </Flex>
                      )}
                    </div>
                  </button>
                );
                return isGrid || bonus ? (
                  <Tooltip
                    key={servant.variantKey}
                    delayDuration={bonus ? 250 : 1000}
                    disableHoverableContent
                    content={
                      <>
                        <Text weight="medium">{displayCnName(servant)}</Text>
                        {details && <Text as="div" size="1">{details}</Text>}
                        {bondInfo && <Text size="1"> · 羁绊 Lv.{bondInfo.level}{bondInfo.canUseDreamfire ? "（可开梦火）" : ""}</Text>}
                        <br />
                        宝具：{servant.noblePhantasmName ?? "宝具未记录"}
                      </>
                    }
                  >
                    {option}
                  </Tooltip>
                ) : option;
              })}
            </div>
          )}
        </div>
      </Dialog.Content>

      {portraitTarget && (
        <PortraitSelectDialog
          open
          onOpenChange={(nextOpen) => {
            if (!nextOpen) setPortraitTarget(null);
          }}
          servantId={portraitTarget.id}
          variantKey={portraitTarget.variantKey}
          servantName={displayCnName(portraitTarget)}
          onSaved={() => {
            setLocalPortraitRefreshKey((key) => key + 1);
            onPortraitSaved?.();
          }}
        />
      )}
    </Dialog.Root>
  );
}
