// GNOME 50 only. Never inspect input events, password text or credentials.
export function promptVisible(shield) {
    const dialog = shield?._dialog;
    const box = dialog?._promptBox;
    return Boolean(shield?.locked && shield._isGreeter === false &&
        shield._shortLightbox?.visible === false && shield._longLightbox?.visible === false &&
        box?.mapped && box.visible && box.opacity > 0 && dialog._activePage === box &&
        dialog._authPrompt?.mapped);
}
