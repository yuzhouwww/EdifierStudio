import React, { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Speaker } from "lucide-react";
import { IS_MAC_UA, type PlatformInfo } from "../types/edifier";

interface TitleBarProps {
  platform: PlatformInfo;
  onMaximizedChange?: (maximized: boolean) => void;
}

/** Native chromeless title bar: WinUI 3 caption buttons on Windows, native traffic lights overlay on macOS. */
export const TitleBar: React.FC<TitleBarProps> = ({ platform, onMaximizedChange }) => {
  const [maximized, setMaximized] = useState(false);
  const isMac = IS_MAC_UA || platform.os === "macos";

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    const win = getCurrentWindow();

    const syncMax = async () => {
      try {
        const m = await win.isMaximized();
        setMaximized(m);
        onMaximizedChange?.(m);
      } catch {
        // ignore outside Tauri runtime
      }
    };

    syncMax();
    win
      .onResized(() => {
        syncMax();
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});

    return () => {
      unlisten?.();
    };
  }, [onMaximizedChange]);

  // macOS: the window uses an overlay title bar, so native traffic lights are drawn by AppKit
  // in the top-left corner. We only reserve space for them and keep the strip draggable.
  if (isMac) {
    return (
      <header
        data-tauri-drag-region
        className="h-7 shrink-0 bg-[#202020] flex items-center justify-between select-none"
      >
        <div
          data-tauri-drag-region
          className="flex items-center pl-[78px] pr-4 h-full min-w-0"
        >
          <span
            data-tauri-drag-region
            className="text-[12px] text-white/70 font-medium tracking-normal truncate"
          >
            Edifier Studio
          </span>
        </div>
        <div data-tauri-drag-region className="flex-1 h-full" />
      </header>
    );
  }

  const handleMinimize = () => {
    getCurrentWindow().minimize().catch(() => {});
  };

  const handleToggleMaximize = () => {
    getCurrentWindow().toggleMaximize().catch(() => {});
  };

  const handleClose = () => {
    getCurrentWindow().close().catch(() => {});
  };

  return (
    <header
      data-tauri-drag-region
      className="h-8 shrink-0 bg-[#202020] flex items-center justify-between select-none"
    >
      {/* Left App Identity (Draggable) */}
      <div
        data-tauri-drag-region
        className="flex items-center gap-2.5 pl-3.5 pr-4 h-full min-w-0"
      >
        <div
          data-tauri-drag-region
          className="w-4 h-4 rounded-[3px] bg-[#60cdff]/15 border border-[#60cdff]/35 flex items-center justify-center shrink-0"
        >
          <Speaker className="w-2.5 h-2.5 text-[#60cdff] pointer-events-none" />
        </div>
        <span
          data-tauri-drag-region
          className="text-[12px] text-white/85 font-normal tracking-normal truncate"
        >
          Edifier Studio
        </span>
      </div>

      {/* Center Drag Fill */}
      <div data-tauri-drag-region className="flex-1 h-full" />

      {/* Right WinUI 3 Caption Controls */}
      <div className="flex items-center h-full shrink-0">
        <button
          type="button"
          onClick={handleMinimize}
          title="最小化"
          aria-label="最小化"
          className="w-[46px] h-full flex items-center justify-center text-white/85 hover:bg-white/[0.06] active:bg-white/[0.04] transition-colors"
        >
          <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
            <path d="M1 5H9" stroke="currentColor" strokeWidth="1" />
          </svg>
        </button>

        <button
          type="button"
          onClick={handleToggleMaximize}
          title={maximized ? "向下还原" : "最大化"}
          aria-label={maximized ? "向下还原" : "最大化"}
          className="w-[46px] h-full flex items-center justify-center text-white/85 hover:bg-white/[0.06] active:bg-white/[0.04] transition-colors"
        >
          {maximized ? (
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
              <path
                d="M2.5 3.5H7.5V8.5H2.5V3.5Z"
                stroke="currentColor"
                strokeWidth="1"
              />
              <path
                d="M3.5 3.5V2H8.5V7H7.5"
                stroke="currentColor"
                strokeWidth="1"
              />
            </svg>
          ) : (
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
              <rect
                x="1.5"
                y="1.5"
                width="7"
                height="7"
                rx="0.5"
                stroke="currentColor"
                strokeWidth="1"
              />
            </svg>
          )}
        </button>

        <button
          type="button"
          onClick={handleClose}
          title="关闭"
          aria-label="关闭"
          className="w-[46px] h-full flex items-center justify-center text-white/85 hover:bg-[#c42b1c] hover:text-white active:bg-[#b3271a] transition-colors"
        >
          <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
            <path
              d="M1.5 1.5L8.5 8.5M8.5 1.5L1.5 8.5"
              stroke="currentColor"
              strokeWidth="1"
              strokeLinecap="round"
            />
          </svg>
        </button>
      </div>
    </header>
  );
};
