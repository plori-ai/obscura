(() => {
  CSS.registerProperty({name: "--tilt", syntax: "<angle>", inherits: false, initialValue: "0deg"});
  CSS.registerProperty({name: "--delays", syntax: "<time>+", inherits: false, initialValue: "0s 0s"});
  const e = document.body.appendChild(document.createElement("div"));
  e.style.fontSize = "8px";
  const effect = e.animate([
    {"--tilt": "calc(sign(1em - 12px) * 20deg)", "--delays": "1s 2s"},
    {"--tilt": "40deg", "--delays": "calc(sign(3em - 12px) * 3s) 4s"}
  ], {duration:1000, fill:"both"});
  effect.pause();
  effect.currentTime = 500;
  const read = k => getComputedStyle(e).getPropertyValue(k).trim();
  return read("--tilt") === "10deg" && read("--delays") === "2s 3s";
})()
