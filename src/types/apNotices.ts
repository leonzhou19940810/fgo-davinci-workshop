export interface ImportantNotice {
  key: string;
  id: number;
  title: string;
  kind: "ap" | "exp" | "success";
  label: string;
  scope: string;
  details: string[];
  period: string | null;
  start: number | null;
  end: number | null;
  permanent: boolean;
  maintenance: boolean;
  status: "active" | "upcoming" | "maintenance" | "unverified";
}
export interface NoticeFeed {
  items: ImportantNotice[];
  loading: boolean;
  incomplete: boolean;
  checkedAt: number | null;
  scannedArticles: number;
  historyComplete: boolean;
  message: string | null;
}
