import type { ChecklistTemplates } from '$api/ChecklistTemplates';
import { request } from './client.js';

export const loadTemplates = () => request<ChecklistTemplates>('GET', '/checklist-templates');
export const saveTemplates = (body: ChecklistTemplates) =>
	request<ChecklistTemplates>('PUT', '/checklist-templates', { body });
