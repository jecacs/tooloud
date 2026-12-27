import { type KeyboardEvent, useId, useLayoutEffect, useRef, useState } from "react";
import "./zoom-menu.css";

interface ZoomMenuProps {
  readonly sizes: readonly number[];
  readonly size: number;
  readonly onSelect: (index: number) => void;
  readonly disabled: boolean;
}

export function ZoomMenu({ sizes, size, onSelect, disabled }: ZoomMenuProps) {
  const [origin, setOrigin] = useState<HTMLElement | null>(null);
  const [highlight, setHighlight] = useState(size);
  const root = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const id = useId();
  const open = origin !== null && !disabled;
  const value = `${sizes[size]} %`;

  // Retire the menu when a score dialog takes over, even if it closes before another interaction.
  if (origin && disabled) setOrigin(null);

  useLayoutEffect(() => {
    const popup = menu.current;
    if (!origin || !popup) return;
    popup.querySelector<HTMLButtonElement>('[tabindex="0"]')?.focus({ preventScroll: true });
    function dismissOutside(event: PointerEvent) {
      if (!(event.target instanceof Node) || root.current?.contains(event.target)) return;
      setOrigin(null);
      // The pointer's normal focus action still runs after this handler.
      if (popup?.contains(document.activeElement) && origin?.isConnected) origin.focus({ preventScroll: true });
    }
    function dismissOnFocus(event: FocusEvent) {
      if (event.target instanceof Node && !popup?.contains(event.target)) setOrigin(null);
    }
    document.addEventListener("pointerdown", dismissOutside, true);
    document.addEventListener("focusin", dismissOnFocus);
    return () => {
      document.removeEventListener("pointerdown", dismissOutside, true);
      document.removeEventListener("focusin", dismissOnFocus);
    };
  }, [origin]);

  function close() {
    setOrigin(null);
    if (origin?.isConnected) origin.focus({ preventScroll: true });
  }

  function menuKey(event: KeyboardEvent<HTMLDivElement>) {
    if (event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
    let target: number;
    switch (event.key) {
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        close();
        return;
      case "ArrowUp":
        target = (highlight + sizes.length - 1) % sizes.length;
        break;
      case "ArrowDown":
        target = (highlight + 1) % sizes.length;
        break;
      case "Home":
        target = 0;
        break;
      case "End":
        target = sizes.length - 1;
        break;
      default:
        if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
        return;
    }
    event.preventDefault();
    event.stopPropagation();
    event.currentTarget.querySelectorAll("button")[target]?.focus({ preventScroll: true });
  }

  return (
    <div className="score-zoom" ref={root}>
      <button
        className="zoom-readout"
        type="button"
        aria-label="Size of the score"
        aria-description={`Current zoom ${value}`}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        disabled={disabled}
        title="Size of the score"
        onPointerDown={(event) => event.preventDefault()}
        onKeyDown={(event) => {
          if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
        }}
        onClick={(event) => {
          if (open) {
            close();
            return;
          }
          const focused = document.activeElement;
          const fromSheet = event.detail > 0 && focused instanceof HTMLElement && focused.matches(".sheet");
          setHighlight(size);
          setOrigin(fromSheet ? focused : event.currentTarget);
        }}
      >
        {value}
      </button>
      <span className="spoken" role="status">
        Score zoom {value}
      </span>
      {open && (
        <div ref={menu} className="zoom-menu" id={id} role="menu" aria-label="Score zoom" onKeyDown={menuKey}>
          {sizes.map((percent, index) => (
            <button
              key={percent}
              type="button"
              role="menuitemradio"
              aria-checked={index === size}
              tabIndex={index === highlight ? 0 : -1}
              onFocus={() => setHighlight(index)}
              onPointerEnter={(event) => event.currentTarget.focus({ preventScroll: true })}
              onClick={() => {
                onSelect(index);
                close();
              }}
            >
              <span className="zoom-check" aria-hidden="true">
                {index === size ? "✓" : ""}
              </span>
              {percent} %
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
