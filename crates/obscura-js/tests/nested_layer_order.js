(() => {
  const style = document.head.appendChild(document.createElement("style"));
  style.textContent = ".card { @layer foreground, background; } @layer background, foreground;"
    + ".card { @layer foreground { --mark: foreground; } } @layer background { .card { --mark: background; } }";
  const card = document.body.appendChild(document.createElement("div"));
  card.className = "card";
  return getComputedStyle(card).getPropertyValue("--mark").trim() === "foreground"
    && style.sheet.cssRules[0].cssRules.length === 0;
})()
