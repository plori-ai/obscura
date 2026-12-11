(() => {
    const doc = document.implementation.createHTMLDocument();
    const events = [];
    class CommentBox extends HTMLElement {
        connectedCallback() { events.push("connect"); }
        disconnectedCallback() { events.push("disconnect"); }
        adoptedCallback(before, after) { events.push(before === document && after === doc ? "out" : "back"); }
    }
    customElements.define("comment-box", CommentBox);
    const host = document.createElement("section");
    const root = host.attachShadow({mode: "closed"});
    const element = root.appendChild(new CommentBox());
    document.body.appendChild(host);
    doc.body.appendChild(host);
    const owned = element.ownerDocument === doc && host.ownerDocument === doc;
    const script = doc.createElement("script");
    script.textContent = "globalThis.__inertDocumentExecuted = true";
    doc.body.appendChild(script);
    const frame = doc.body.appendChild(doc.createElement("iframe"));
    const connected = doc.isConnected && doc.body.isConnected && element.isConnected;
    const inert = !globalThis.__inertDocumentExecuted && frame.contentWindow === null;
    document.adoptNode(host);
    return [owned, connected, inert, !element.isConnected, element.ownerDocument === document, events];
})()
