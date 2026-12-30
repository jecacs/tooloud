const marker = "data-native-overlay-scrollbars";

/** Tracks whether forced scrollbars reserve space in this document. */
export function observeOverlayScrollbars(root: HTMLElement): () => void {
  const { body, defaultView } = root.ownerDocument;
  if (
    !root.isConnected ||
    !body ||
    typeof defaultView?.ResizeObserver !== "function" ||
    !defaultView.CSS?.supports("scrollbar-width", "none")
  )
    return () => {};

  const probe = root.ownerDocument.createElement("div");
  const content = root.ownerDocument.createElement("div");
  probe.inert = true;
  probe.setAttribute("aria-hidden", "true");
  Object.assign(probe.style, {
    position: "fixed",
    top: "0",
    left: "0",
    width: "64px",
    height: "64px",
    padding: "0",
    border: "0",
    overflow: "scroll",
    scrollbarWidth: "auto",
    visibility: "hidden",
    pointerEvents: "none",
  });
  Object.assign(content.style, { width: "128px", height: "128px" });
  probe.append(content);
  body.append(probe);

  let active = true;
  const update = () => {
    if (!active) return;
    const { clientWidth, clientHeight, offsetWidth, offsetHeight, scrollWidth, scrollHeight } = probe;
    const overlay =
      offsetWidth > 0 &&
      offsetHeight > 0 &&
      clientWidth === offsetWidth &&
      clientHeight === offsetHeight &&
      scrollWidth > clientWidth &&
      scrollHeight > clientHeight;
    root.toggleAttribute(marker, overlay);
  };

  // Only the probe's content box changes when the platform starts or stops reserving gutter space.
  const observer = new defaultView.ResizeObserver(update);
  observer.observe(probe, { box: "content-box" });
  update();
  return () => {
    active = false;
    observer.disconnect();
    probe.remove();
    root.removeAttribute(marker);
  };
}
