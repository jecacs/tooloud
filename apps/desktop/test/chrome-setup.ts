import { aroundEach } from "vitest";
import { assertPageComplaints } from "./chrome-complaints.ts";

aroundEach(assertPageComplaints);
