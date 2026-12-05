import type { Assignment } from '$api/Assignment';
import type { AssignmentListQuery } from '$api/AssignmentListQuery';
import type { AssignmentMark } from '$api/AssignmentMark';
import type { AssignmentNotice } from '$api/AssignmentNotice';
import type { AssignmentNoticeUpdate } from '$api/AssignmentNoticeUpdate';
import type { AssignmentPage } from '$api/AssignmentPage';
import type { AssignmentPerson } from '$api/AssignmentPerson';
import type { NewAssignment } from '$api/NewAssignment';
import { request } from './client.js';

export const listAssignments = (query: AssignmentListQuery, signal?: AbortSignal) =>
	request<AssignmentPage>('GET', '/assignments', { query, signal });

export const getAssignment = (id: number, signal?: AbortSignal) =>
	request<Assignment>('GET', `/assignments/${id}`, { signal });

export const assignmentEmployees = (signal?: AbortSignal) =>
	request<AssignmentPerson[]>('GET', '/assignments/employees', { signal });

export const createAssignment = (body: NewAssignment) =>
	request<Assignment>('POST', '/assignments', { body });

export const markAssignment = (id: number, done: boolean) =>
	request<Assignment>('PUT', `/assignments/${id}/completion`, {
		body: { done } satisfies AssignmentMark
	});

export const markAssignmentStep = (id: number, index: number, done: boolean) =>
	request<Assignment>('PUT', `/assignments/${id}/steps/${index}`, {
		body: { done } satisfies AssignmentMark
	});

export const getAssignmentNotice = (signal?: AbortSignal) =>
	request<AssignmentNotice>('GET', '/assignments/announcement', { signal });

export const saveAssignmentNotice = (body: AssignmentNoticeUpdate) =>
	request<AssignmentNotice>('PUT', '/assignments/announcement', { body });
