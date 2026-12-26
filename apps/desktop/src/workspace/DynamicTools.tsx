import type { DynamicMark } from "@too-loud/notation-adapter";
import { type ReactNode, useState, useSyncExternalStore } from "react";
import { DYNAMICS, type DynamicGesture, dynamicsInBar } from "../editor/dynamics.ts";
import {
  currentBar,
  currentStop,
  dynamicAttack,
  dynamicGesture,
  type Editor,
  type EditorState,
  hasRemovableBarDynamic,
  removeBarDynamic,
} from "../editor/editor.ts";
import { Tool } from "./Frame.tsx";
import "./dynamics.css";

const PAGE_SIZE = 8;
const singleVoice = "Dynamics can be edited only on a staff with one voice";
const voiceOverride = "A voice-specific dynamic is written at this position";

export function DynamicTools({
  editor,
  state,
  attackReady,
  barReady,
  onUse,
  children,
}: {
  readonly editor: Editor;
  readonly state: EditorState;
  readonly attackReady: boolean;
  readonly barReady: boolean;
  readonly onUse: (gesture: DynamicGesture) => void;
  readonly children: ReactNode;
}) {
  const available = useSyncExternalStore(editor.subscribeDynamicAvailability, editor.dynamicAvailable);
  const bar = currentBar(state);
  const { number } = currentStop(state);
  const attack = dynamicAttack(state);
  const { readout, voiceOverrides } = dynamicsInBar(bar);
  const canRemove = barReady && hasRemovableBarDynamic(state);
  const disabledReason =
    bar.voices.length !== 1
      ? singleVoice
      : attack && !attack.editable
        ? voiceOverride
        : "Select an editable note or chord attack on the current staff";
  const apply = (gesture: DynamicGesture | null, ready: boolean) => () => {
    if (gesture && ready && state === editor.state() && editor.dynamicAvailable()) onUse(gesture);
  };
  return (
    <>
      <fieldset className="palette-dynamics" aria-label="Dynamics">
        {DYNAMICS.map(([level, label]) => {
          const gesture = dynamicGesture(state, level);
          const pressed = attack?.level === level;
          return (
            <Tool
              key={level}
              label={label}
              hint={pressed ? "Clear written dynamic" : "Write at the selected attack"}
              pressed={pressed}
              disabled={!available || !attackReady || gesture === null}
              disabledReason={disabledReason}
              onUse={apply(gesture, attackReady)}
            >
              <span className="palette-type">{level}</span>
            </Tool>
          );
        })}
        {children}
      </fieldset>
      {readout.length > 0 && (
        <WrittenDynamics
          key={JSON.stringify([state.page.score.session, state.page.staff, bar.measure])}
          number={number}
          marks={readout}
          render={(mark) => {
            const gesture = removeBarDynamic(state, mark);
            const position = mark.onset === "0" ? "start of bar" : `${mark.onset} quarter notes from start`;
            const scope = mark.voice === null ? "Staff" : `Voice ${mark.voice}`;
            return (
              <li key={`${mark.voice} ${mark.onset}`}>
                <span>
                  <span className="palette-type">{mark.level}</span> · {scope} · {position}
                </span>
                {mark.voice === null && (
                  <Tool
                    label={`Remove ${mark.level} in bar ${number}, ${position}`}
                    disabled={!available || !canRemove || gesture === null}
                    disabledReason={
                      bar.voices.length !== 1
                        ? singleVoice
                        : voiceOverrides.has(mark.onset)
                          ? voiceOverride
                          : "The written position is unavailable for editing"
                    }
                    onUse={apply(gesture, canRemove)}
                  >
                    <span aria-hidden="true">×</span>
                  </Tool>
                )}
              </li>
            );
          }}
        />
      )}
    </>
  );
}

function WrittenDynamics({
  number,
  marks,
  render,
}: {
  readonly number: number;
  readonly marks: readonly DynamicMark[];
  readonly render: (mark: DynamicMark) => ReactNode;
}) {
  const [page, setPage] = useState(0);
  const last = Math.ceil(marks.length / PAGE_SIZE) - 1;
  const current = Math.min(page, last);
  const first = current * PAGE_SIZE;
  const end = Math.min(first + PAGE_SIZE, marks.length);
  const navigation = [
    ["First dynamics page", "«", 0],
    ["Previous dynamics page", "‹", Math.max(current - 1, 0)],
    ["Next dynamics page", "›", Math.min(current + 1, last)],
    ["Last dynamics page", "»", last],
  ] as const;
  return (
    <div className="palette-written-dynamics">
      {last > 0 && (
        <fieldset className="palette-dynamic-pages" aria-label="Written dynamics pages">
          <span role="status">{`${first + 1}–${end} of ${marks.length}`}</span>
          {navigation.map(([label, symbol, target]) => (
            <button
              key={label}
              type="button"
              aria-label={label}
              title={label}
              aria-disabled={target === current}
              onClick={() => {
                if (target !== current) setPage(target);
              }}
            >
              <span aria-hidden="true">{symbol}</span>
            </button>
          ))}
        </fieldset>
      )}
      <ul className="palette-dynamic-readout" aria-label={`Written dynamics in bar ${number}`}>
        {marks.slice(first, end).map(render)}
      </ul>
    </div>
  );
}
