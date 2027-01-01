export const AI_PROVIDERS = [
  {
    id: 'notable',
    name: 'Notable AI',
    base: 'https://notable.252123.xyz/v1/ai',
    model: 'deepseek-chat'
  },
  { id: 'deepseek', name: 'DeepSeek', base: 'https://api.deepseek.com/v1', model: 'deepseek-chat' },
  { id: 'openai', name: 'OpenAI', base: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  {
    id: 'anthropic',
    name: 'Anthropic Claude（Messages 协议）',
    base: 'https://api.anthropic.com/v1',
    model: 'claude-sonnet-4-20250514'
  },
  {
    id: 'gemini',
    name: 'Google Gemini（原生协议）',
    base: 'https://generativelanguage.googleapis.com/v1beta',
    model: 'gemini-2.5-flash'
  },
  {
    id: 'qwen',
    name: '通义千问 / 阿里云百炼',
    base: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    model: 'qwen-plus'
  },
  { id: 'moonshot', name: 'Kimi / 月之暗面', base: 'https://api.moonshot.cn/v1', model: 'kimi-latest' },
  { id: 'zhipu', name: '智谱 GLM', base: 'https://open.bigmodel.cn/api/paas/v4', model: 'glm-4.5' },
  {
    id: 'doubao',
    name: '豆包 / 火山方舟',
    base: 'https://ark.cn-beijing.volces.com/api/v3',
    model: 'doubao-seed-1-6-250615'
  },
  {
    id: 'siliconflow',
    name: '硅基流动 SiliconFlow',
    base: 'https://api.siliconflow.cn/v1',
    model: 'deepseek-ai/DeepSeek-V3'
  },
  {
    id: 'openrouter',
    name: 'OpenRouter',
    base: 'https://openrouter.ai/api/v1',
    model: 'openai/gpt-4o-mini'
  },
  { id: 'groq', name: 'Groq', base: 'https://api.groq.com/openai/v1', model: 'llama-3.3-70b-versatile' },
  { id: 'xai', name: 'xAI Grok', base: 'https://api.x.ai/v1', model: 'grok-3-mini' },
  { id: 'minimax', name: 'MiniMax', base: 'https://api.minimaxi.com/v1', model: 'MiniMax-Text-01' },
  { id: 'stepfun', name: '阶跃星辰 StepFun', base: 'https://api.stepfun.com/v1', model: 'step-2-16k' },
  {
    id: 'qianfan',
    name: '百度千帆 / 文心',
    base: 'https://qianfan.baidubce.com/v2',
    model: 'ernie-4.5-turbo-128k'
  },
  {
    id: 'hunyuan',
    name: '腾讯混元',
    base: 'https://api.hunyuan.cloud.tencent.com/v1',
    model: 'hunyuan-turbos-latest'
  },
  {
    id: 'spark',
    name: '讯飞星火',
    base: 'https://spark-api-open.xf-yun.com/v1',
    model: 'generalv3.5'
  },
  { id: 'ollama', name: 'Ollama（本地）', base: 'http://localhost:11434/v1', model: 'qwen2.5:7b' },
  { id: 'lmstudio', name: 'LM Studio（本地）', base: 'http://localhost:1234/v1', model: 'local-model' },
  { id: 'custom', name: '自定义（OpenAI 兼容）', base: '', model: '' }
]

export const findProvider = (id) =>
  AI_PROVIDERS.find((p) => p.id === id) || AI_PROVIDERS[AI_PROVIDERS.length - 1]

export const providerRequiresKey = (id) => !['ollama', 'lmstudio', 'custom'].includes(id)
