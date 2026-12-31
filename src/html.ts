export const escapeHtml = (text: string) => text.replace(/[&<>"']/g, (char) => `&#${char.charCodeAt(0)};`);

export const each = <T>(items: T[], template: (item: T, index: number) => string) =>
  items.map(template).join("");

export const when = (condition: unknown, content: string) => (condition ? content : "");

export const disabledIf = (condition: boolean) => when(condition, "disabled");
