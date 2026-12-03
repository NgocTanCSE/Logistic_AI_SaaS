import { IsString, Length, Matches } from "class-validator"

export class VerifyTrackingDto {
  @IsString()
  @Length(4, 4)
  @Matches(/^\d{4}$/)
  last4!: string
}
