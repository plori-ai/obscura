(() => {
    const registry = customElements;
    const host = document.createElement("div");
    const root = host.attachShadow({mode: "closed"});
    const first = root.appendChild(document.createElement("first-widget"));
    const second = host.appendChild(document.createElement("second-widget"));
    const calls = [];
    class Second extends HTMLElement { constructor() { super(); calls.push("second"); } }
    class First extends HTMLElement { constructor() { super(); calls.push("first"); } }
    registry.define("second-widget", Second);
    registry.define("first-widget", First);
    const descriptor = Object.getOwnPropertyDescriptor(window, "customElements");
    try {
        Object.defineProperty(window, "customElements", {value: {}, configurable: true});
        registry.upgrade(document.createAttribute("label"));
        registry.upgrade(host);
        const created = document.createElement("first-widget");
        return [first instanceof First, second instanceof Second, created instanceof First,
                new Second() instanceof Second, calls];
    } finally {
        Object.defineProperty(window, "customElements", descriptor);
    }
})()
