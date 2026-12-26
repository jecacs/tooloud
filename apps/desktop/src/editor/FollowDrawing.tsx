import { type LayoutRequest, type Renderer, type Shown, Stage } from "@too-loud/notation-adapter";
import { type ReactElement, useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Editor } from "./editor.ts";
import { FOLLOW_WAIT_MS, type FollowPage } from "./follow.ts";
import { type FollowInk, Playhead } from "./Playhead.tsx";

interface Props {
  readonly editor: Editor;
  readonly page: FollowPage | null;
  readonly heading: ReactElement;
  readonly width: number;
  readonly scale: number;
  readonly staff: string;
  readonly voice: number;
  readonly createRenderer: () => Renderer;
  readonly isActive: (page: FollowPage) => boolean;
  readonly onReveal: (ink: FollowInk, host: HTMLElement) => void;
}

interface Drawn {
  readonly request: LayoutRequest;
  readonly shown: Shown;
}

/** Disposable, read-only ink. An older engraving can never expose its DOM. */
export function FollowDrawing({
  editor,
  page,
  heading,
  width,
  scale,
  staff,
  voice,
  createRenderer,
  isActive,
  onReveal,
}: Props) {
  const host = useRef<HTMLDivElement>(null);
  const stage = useRef<Stage | null>(null);
  const queued = useRef<(() => void) | null>(null);
  const rendering = useRef(false);
  const pump = useCallback(() => {
    if (rendering.current) return;
    const start = queued.current;
    queued.current = null;
    start?.();
  }, []);
  const request = useMemo(
    () => (page?.score && width > 0 ? { score: page.score, width, scale } : null),
    [page, width, scale],
  );
  const [drawn, setDrawn] = useState<Drawn | null>(null);

  useLayoutEffect(() => {
    if (!page || !request || !host.current) return;
    const element = host.current;
    let active = true;
    const isCurrent = () => active && isActive(page) && element.clientWidth === request.width;
    const fail = () => {
      if (isCurrent()) editor.failFollowPage(page.id, "The playback page could not be drawn.");
    };
    const timeout = setTimeout(fail, FOLLOW_WAIT_MS);
    let frame: number | null = null;
    let created: Stage | null = null;
    const complete = () => {
      rendering.current = false;
      pump();
    };
    const start = () => {
      rendering.current = true;
      // Give input and the audio scheduler a turn before the bounded engraving.
      frame = requestAnimationFrame(() => {
        frame = null;
        if (!isCurrent()) {
          complete();
          return;
        }
        try {
          const drawing = new Stage(element, createRenderer());
          created = drawing;
          stage.current = drawing;
          void drawing
            .show(request)
            .then((shown) => {
              if (!shown || drawing.shown !== shown || !isCurrent()) return;
              clearTimeout(timeout);
              setDrawn({ request, shown });
            }, fail)
            .finally(complete);
        } catch {
          fail();
          complete();
        }
      });
    };
    queued.current = start;
    pump();

    return () => {
      active = false;
      clearTimeout(timeout);
      if (queued.current === start) queued.current = null;
      if (created) {
        created.dispose();
        stage.current = null;
      }
      if (frame !== null) {
        cancelAnimationFrame(frame);
        complete();
      }
    };
  }, [editor, page, request, createRenderer, isActive, pump]);

  const shown = drawn?.request === request && stage.current?.shown === drawn?.shown ? drawn?.shown : null;
  return (
    <>
      {shown?.score.measures[0]?.number === 1 && heading}
      <div className="page playback-page" hidden={!page} aria-hidden="true">
        <div ref={host} className="playback-drawing" style={shown ? undefined : { visibility: "hidden" }} />
        {page && request && shown && (
          <div className="marks">
            <Playhead
              editor={editor}
              shown={shown}
              staff={staff}
              voice={voice}
              isCurrent={() => stage.current?.shown === shown && isActive(page) && host.current?.clientWidth === width}
              onReveal={(ink) => {
                if (host.current) onReveal(ink, host.current);
              }}
            />
          </div>
        )}
      </div>
    </>
  );
}
