import fixture from '../../crates/adk-studio-core/tests/fixtures/contract-v1.json'

type CanonicalContractProbe = {
  project: {
    schema_version: string
    project_id: string
    name: string
    agents: Record<string, unknown>
    workflows: Record<string, unknown>
    teams: Record<string, unknown>
    entrypoints: Record<string, unknown>
    settings: {
      default_runtime_target: string
      strict_validation: boolean
    }
    vendor_extensions: Record<string, unknown>
  }
  layout: {
    schema_version: string
    project_id: string
    canvases: Record<string, unknown>
  }
}

const contract: CanonicalContractProbe = fixture

describe('canonical Rust contract fixture', () => {
  it('is consumed by TypeScript without a second serialized fixture', () => {
    expect(contract.project.schema_version).toBe('1.0')
    expect(contract.project.project_id).toBe(contract.layout.project_id)
    expect(contract.project.settings.default_runtime_target).toBe('native')
    expect(contract.project.settings.strict_validation).toBe(true)
  })
})
