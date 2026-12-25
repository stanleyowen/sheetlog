// The file that tells Office about the add-in: its name, its button and where the panel lives.
// It only asks to read documents, so the panel can never change one.

/** Excel, Word and PowerPoint. */
const HOSTS = ['Workbook', 'Document', 'Presentation'];

const esc = (s: string) => s.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

export function manifest(publicUrl: string): string {
  const u = esc(publicUrl);
  const icons = (tag: string) => `<${tag}>
                    <bt:Image size="16" resid="Icon16"/>
                    <bt:Image size="32" resid="Icon32"/>
                    <bt:Image size="80" resid="Icon80"/>
                  </${tag}>`;
  const host = (type: string) => `      <Host xsi:type="${type}">
        <DesktopFormFactor>
          <ExtensionPoint xsi:type="PrimaryCommandSurface">
            <OfficeTab id="TabHome">
              <Group id="Sheetlog.Group">
                <Label resid="Name"/>
                ${icons('Icon')}
                <Control xsi:type="Button" id="Sheetlog.Open">
                  <Label resid="Button"/>
                  <Supertip>
                    <Title resid="Button"/>
                    <Description resid="Tip"/>
                  </Supertip>
                  ${icons('Icon')}
                  <Action xsi:type="ShowTaskpane">
                    <TaskpaneId>SheetlogPanel</TaskpaneId>
                    <SourceLocation resid="Panel"/>
                  </Action>
                </Control>
              </Group>
            </OfficeTab>
          </ExtensionPoint>
        </DesktopFormFactor>
      </Host>
`;
  return `<?xml version="1.0" encoding="UTF-8"?>
<OfficeApp xmlns="http://schemas.microsoft.com/office/appforoffice/1.1" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:bt="http://schemas.microsoft.com/office/officeappbasictypes/1.0" xsi:type="TaskPaneApp">
  <Id>5b0c6d0e-6c0b-4f0e-9a53-7f3f2d1f8a41</Id>
  <Version>1.1.0.0</Version>
  <ProviderName>Sheetlog</ProviderName>
  <DefaultLocale>en-US</DefaultLocale>
  <DisplayName DefaultValue="Sheetlog"/>
  <Description DefaultValue="See earlier versions of this file and what changed. Needs the Sheetlog app on this computer."/>
  <IconUrl DefaultValue="${u}/icon-32.png"/>
  <HighResolutionIconUrl DefaultValue="${u}/icon-64.png"/>
  <SupportUrl DefaultValue="${u}/panel.html"/>
  <Hosts>
${HOSTS.map((h) => `    <Host Name="${h}"/>\n`).join('')}  </Hosts>
  <DefaultSettings>
    <SourceLocation DefaultValue="${u}/panel.html"/>
  </DefaultSettings>
  <Permissions>ReadDocument</Permissions>
  <VersionOverrides xmlns="http://schemas.microsoft.com/office/taskpaneappversionoverrides" xsi:type="VersionOverridesV1_0">
    <Hosts>
${HOSTS.map(host).join('')}    </Hosts>
    <Resources>
      <bt:Images>
        <bt:Image id="Icon16" DefaultValue="${u}/icon-16.png"/>
        <bt:Image id="Icon32" DefaultValue="${u}/icon-32.png"/>
        <bt:Image id="Icon80" DefaultValue="${u}/icon-80.png"/>
      </bt:Images>
      <bt:Urls>
        <bt:Url id="Panel" DefaultValue="${u}/panel.html"/>
      </bt:Urls>
      <bt:ShortStrings>
        <bt:String id="Name" DefaultValue="Sheetlog"/>
        <bt:String id="Button" DefaultValue="Versions"/>
      </bt:ShortStrings>
      <bt:LongStrings>
        <bt:String id="Tip" DefaultValue="See earlier versions of this file and what changed."/>
      </bt:LongStrings>
    </Resources>
  </VersionOverrides>
</OfficeApp>
`;
}
