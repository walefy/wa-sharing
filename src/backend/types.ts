export type SourceKind = "screen" | "window";

export type Source = {
  id: string;
  kind: SourceKind;
  title: string;
  detail: string;
};

export type Quality = {
  height: 720 | 1080;
  fps: 30 | 60;
};

export type SoundChoice = {
  enabled: boolean;
  program: string | null;
};

export type SoundPrograms = {
  automatic: boolean;
  names: string[];
};

export type SoundStatus = "off" | "waiting" | "on";

export type Stats = {
  code: string;
  ready: boolean;
  fps: number;
  mbps: number;
  sound: SoundStatus;
  viewers: string[];
};

export type Level = "ok" | "warn" | "fail";

export type Check = {
  area: string;
  name: string;
  level: Level;
  result: string;
  fix?: string;
};

export type JoinRequest = {
  id: string;
  name: string;
};

export type Events = {
  joinRequested(request: JoinRequest): void;
  joinWaiting(): void;
  shareEnded(reason: string | null): void;
  watchEnded(reason: string | null): void;
};

export interface Backend {
  isDemo: boolean;
  sources(): Promise<Source[]>;
  thumbnail(sourceId: string): Promise<Blob | null>;
  soundPrograms(): Promise<SoundPrograms | null>;
  startShare(sourceId: string, quality: Quality, sound: SoundChoice): Promise<void>;
  stopShare(): Promise<void>;
  stats(): Promise<Stats>;
  answerRequest(id: string, accept: boolean): Promise<void>;
  joinRoom(code: string, name: string): Promise<void>;
  leaveRoom(): Promise<void>;
  setVolume(volume: number): Promise<void>;
  diagnose(onCheck: (check: Check) => void): Promise<void>;
  listen(events: Events): void;
}
