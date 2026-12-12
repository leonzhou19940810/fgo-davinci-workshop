export interface SelectedServantLevel {
  current: number;
  cap: number;
  remaining: number | null;
  name: string | null;
  emberClass: string | null;
}

export interface EmberPlan {
  experience: number;
  cards: number;
  missing: number;
  stockExperience?: number;
}

export interface EmberBatch {
  servant: string;
  current: number;
  cap: number;
  remaining: number;
  goal: number;
  experience: number;
  qp: number;
  stars: number[];
  portrait: number[];
  badges: number[][];
}
