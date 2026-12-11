(() => {
  const sheet = document.head.appendChild(document.createElement("style"));
  sheet.textContent = String.raw`.probe { --\61: green; --a: var(--unused, !); color: var(--a);
    width: max(attr(data-span type(<length>), 35px), 12px);
    background-color: attr(data-ink type(<color>), red); }`;
  const box = document.body.appendChild(document.createElement("div"));
  box.className = "probe";
  box.setAttribute("data-span", "28px");
  box.setAttribute("data-ink", "rgb(0 128 0)");
  const read = () => {
    const s = getComputedStyle(box);
    return [s.width, s.color, s.backgroundColor].join("/");
  };
  if (read() !== "28px/rgb(0, 128, 0)/rgb(0, 128, 0)") return false;
  box.style.height = "calc((attr(data-lines px, 7px) + 1px) * 2)";
  box.setAttribute("data-lines", "14");
  if (getComputedStyle(box).height !== "30px") return false;
  box.removeAttribute("data-span");
  box.setAttribute("data-ink", "invalid");
  if (read() !== "35px/rgb(0, 128, 0)/rgb(255, 0, 0)") return false;
  sheet.textContent += ".reset { direction:rtl;display:block;background-color:red } .reset { all:initial }";
  box.className = "reset";
  const reset = getComputedStyle(box);
  return reset.display === "inline" && reset.direction === "rtl" && reset.backgroundColor === "rgba(0, 0, 0, 0)";
})()
