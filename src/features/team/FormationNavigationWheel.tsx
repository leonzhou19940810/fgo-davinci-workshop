import { useCallback, useId, useRef, useState, type KeyboardEvent } from "react";
import { Popover } from "@radix-ui/themes";
import { CheckIcon, ChevronDownIcon, ChevronUpIcon, Cross2Icon } from "@radix-ui/react-icons";

interface Destination {
  label: string;
  enter: () => void;
  disabled?: boolean;
}

const ROW_HEIGHT = 42;
const ANGLE_STEP = Math.PI / 6;
const RADIUS = ROW_HEIGHT / ANGLE_STEP;

// Project each row onto the front of a horizontal cylinder. Its untransformed
// wrapper remains a regular snap target, including between two destinations.
function drumFaceStyle(offset: number) {
  const angle = offset * ANGLE_STEP;
  const facing = Math.cos(angle);
  const depth = RADIUS * (facing - 1);
  const shift = RADIUS * Math.sin(angle) - offset * ROW_HEIGHT;
  return {
    transform: `translateY(${shift}px) perspective(300px) translateZ(${depth}px) rotateX(${-angle}rad)`,
    opacity: Math.max(0.14, facing ** 3),
  };
}

export function FormationNavigationWheel({ destinations }: { destinations: Destination[] }) {
  const count = destinations.length;
  // Start in the middle copy so the first and last destinations meet on the dial.
  const initial = count + destinations.findIndex(item => item.label === "编队");
  const [open, setOpen] = useState(false);
  const [position, setPosition] = useState(initial);
  const list = useRef<HTMLDivElement | null>(null);
  const detachWheel = useRef<() => void>();
  const settleTimer = useRef<ReturnType<typeof setTimeout>>();
  const id = useId();
  const row = Math.round(position);
  const selected = destinations[row % count];

  // Browser wheel units vary: desktop mice send lines (or ~100 px per notch),
  // while a Mac trackpad emits many small pixel deltas, including momentum.
  const attachList = useCallback((element: HTMLDivElement | null) => {
    detachWheel.current?.();
    list.current = element;
    if (!element) return;
    const handleWheel = (event: WheelEvent) => {
      if (event.ctrlKey || !event.deltaY || Math.abs(event.deltaX) > Math.abs(event.deltaY)) return;
      event.preventDefault();
      clearTimeout(settleTimer.current);
      const pixels = event.deltaMode === 0
        ? Math.max(-ROW_HEIGHT, Math.min(ROW_HEIGHT, event.deltaY * 0.4))
        : Math.sign(event.deltaY) * ROW_HEIGHT;
      const raw = element.scrollTop / ROW_HEIGHT + pixels / ROW_HEIGHT;
      const next = count + ((raw % count) + count) % count;
      element.scrollTop = next * ROW_HEIGHT;
      setPosition(next);
      settleTimer.current = setTimeout(() => {
        const snapped = Math.round(element.scrollTop / ROW_HEIGHT);
        element.scrollTop = snapped * ROW_HEIGHT;
        setPosition(snapped);
      }, 160);
    };
    element.addEventListener("wheel", handleWheel, { passive: false });
    detachWheel.current = () => {
      clearTimeout(settleTimer.current);
      element.removeEventListener("wheel", handleWheel);
    };
  }, [count]);

  function enter(item: Destination) {
    if (item.disabled) return;
    setOpen(false);
    item.enter();
  }

  function readScroll(element: HTMLDivElement) {
    let next = element.scrollTop / ROW_HEIGHT;
    // Recenter only at a physical end, on an identical face. Everywhere
    // between the ends the browser retains the native scroll momentum.
    const last = 3 * count - 1;
    if (next <= 0 || next >= last) {
      next = next <= 0 ? count : 2 * count - 1;
      element.scrollTop = next * ROW_HEIGHT;
    }
    setPosition(next);
  }

  function handleKey(event: KeyboardEvent<HTMLDivElement>) {
    let next: number;
    switch (event.key) {
      case "ArrowDown": next = row + 1; break;
      case "ArrowUp": next = row - 1; break;
      case "Home": next = count; break;
      case "End": next = count * 2 - 1; break;
      case "Enter":
      case " ":
        event.preventDefault();
        enter(selected);
        return;
      default: return;
    }
    event.preventDefault();
    clearTimeout(settleTimer.current);
    const target = count + (next % count);
    event.currentTarget.scrollTop = target * ROW_HEIGHT;
    setPosition(target);
  }

  return <Popover.Root open={open} onOpenChange={value => {
    clearTimeout(settleTimer.current);
    // Radix keeps content mounted during its exit animation. A quick reopen
    // must reset the physical drum as well as the selected label.
    if (list.current) list.current.scrollTop = initial * ROW_HEIGHT;
    setPosition(initial);
    setOpen(value);
  }}>
    <h1 className="formation-nav-heading" aria-label="编队">
      <Popover.Trigger>
        <button type="button" className="formation-nav-trigger" aria-label="编队，切换页面">
          <span><small>FORMATION</small>编队</span>
          <span className="formation-nav-chevrons" aria-hidden="true"><ChevronUpIcon /><ChevronDownIcon /></span>
        </button>
      </Popover.Trigger>
    </h1>
    <Popover.Content className="formation-nav-popover" align="start" sideOffset={6}
      aria-label="页面转盘" onOpenAutoFocus={event => {
        event.preventDefault();
        if (list.current) {
          list.current.scrollTop = initial * ROW_HEIGHT;
          list.current.focus({ preventScroll: true });
        }
      }}>
      <div className="formation-wheel-toolbar">
        <Popover.Close><button type="button" aria-label="取消切换"><Cross2Icon /></button></Popover.Close>
        <span>切换页面</span>
        <button type="button" className="formation-wheel-confirm" aria-label={`进入${selected.label}`}
          disabled={selected.disabled} onClick={() => enter(selected)}><CheckIcon /></button>
      </div>
      <div className="formation-wheel" style={{ "--wheel-row": ROW_HEIGHT + "px" } as React.CSSProperties}>
        <div ref={attachList} role="listbox" tabIndex={0} aria-label="选择页面" aria-activedescendant={id + row}
          className="formation-wheel-list" onKeyDown={handleKey} onScroll={event => readScroll(event.currentTarget)}>
          {Array.from({ length: 3 * count }, (_, i) => {
            const offset = i - position;
            const item = destinations[i % count];
            const visible = offset >= -count / 2 && offset < count / 2 && Math.abs(offset) < 3;
            return <div key={i} className="formation-wheel-detent" role="presentation">
              {visible && <div role="option" id={id + i} aria-selected={i === row}
                aria-disabled={item.disabled || undefined} className="formation-wheel-option"
                style={drumFaceStyle(offset)} onClick={() => enter(item)}>{item.label}</div>}
            </div>;
          })}
        </div>
      </div>
      <div className="formation-wheel-hint">滚轮或 ↑ ↓ 选择 · Enter 进入</div>
    </Popover.Content>
  </Popover.Root>;
}
