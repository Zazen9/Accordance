// The viewport can be the same size when its contents grow, so observe both.
if (timeline) {
    const content = timeline.querySelector(".timeline-content");
    const bottom = () => timeline.scrollHeight - timeline.clientHeight;
    let previousBottom = bottom();
    let following = true;
    const recordScroll = () => {
        // A scroll event can arrive after layout changes but before the resize
        // callback. The previous bottom still counts in that frame.
        following = Math.min(previousBottom, bottom()) - timeline.scrollTop <= 2;
    };

    timeline.scrollTop = previousBottom;
    timeline.addEventListener("scroll", recordScroll, { passive: true });
    const observer = new ResizeObserver(() => {
        previousBottom = bottom();
        if (following) timeline.scrollTop = previousBottom;
    });
    observer.observe(timeline);
    observer.observe(content);

    try {
        await dioxus.recv();
    } finally {
        observer.disconnect();
        timeline.removeEventListener("scroll", recordScroll);
    }
}
