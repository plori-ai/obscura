(() => {
    class StatusPanel extends HTMLElement {
        constructor() { super(); this.states = this.attachInternals().states; }
    }
    customElements.define("status-panel", StatusPanel);
    const node = document.body.appendChild(new StatusPanel());
    const states = node.states;
    states.add("before");
    const frame = document.body.appendChild(document.createElement("iframe"));
    const dest = frame.contentDocument;
    dest.body.appendChild(node);
    const kept = dest.querySelector(":state(before)") === node;
    states.add("after");
    const added = dest.querySelector(":state(after)") === node && !document.querySelector(":state(after)");
    states.delete("before");
    const removed = !dest.querySelector(":state(before)");
    states.clear();
    return [kept, added, removed, !dest.querySelector(":state(after)"), node.states === states];
})()
